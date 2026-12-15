use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use wasapi::{
    AudioClient, AudioClientProperties, DeviceEnumerator, DeviceState, Direction, Role, SampleType,
    StreamCategory, StreamMode, StreamOption, TimingMode, WasapiError, WaveFormat,
};

use crate::TARGET_SAMPLE_RATE;
use crate::buffer_mode::BufferMode;
use crate::device::ensure_com_mta;
use crate::error::EngineError;
use crate::logger::{AudioLogEvent, AudioLogProducer, AudioRole, push_audio_event};
use crate::mmcss::MmcssGuard;
use crate::resampler::{AdaptiveRingResampler, PullStatus};

/// Satu frame audio stereo (`f32`) untuk pertukaran antar-thread secara lock-free.
#[repr(C)]
#[derive(Copy, Clone, Default, Debug, PartialEq)]
pub struct StereoFrame {
    pub l: f32,
    pub r: f32,
}

/// Konteks lock-free yang dipakai oleh implementasi [`VirtualOutputSink`].
pub struct OutputLoopContext<'a> {
    pub stop_flag: &'a AtomicBool,
    pub connected: &'a AtomicBool,
    pub needs_audio: &'a AtomicBool,
    pub underrun_count: &'a AtomicU64,
    pub overrun_count: &'a AtomicU64,
    pub log_tx: &'a mut AudioLogProducer,
    pub buffer_mode: BufferMode,
}

/// Abstraksi jalur output (OUT 1 Monitor / OUT 2 Mic Virtual).
///
/// Jalur OUT 2 saat ini memakai [`WasapiOutputSink`] (ke VB-Cable) atau
/// [`PacedNullOutputSink`] bila VB-Cable belum dipasang. Kelak driver kernel
/// mic virtual buatan sendiri cukup mengimplementasikan trait ini.
pub trait VirtualOutputSink: Send {
    fn name(&self) -> &str;
    fn sample_rate(&self) -> u32;
    fn channels(&self) -> u16;

    /// Menjalankan loop audio output hingga `control.stop_flag` bernilai `true`.
    fn run(
        &mut self,
        consumer: &mut rtrb::Consumer<StereoFrame>,
        control: OutputLoopContext<'_>,
    ) -> Result<(), EngineError>;
}

/// Implementasi [`VirtualOutputSink`] melalui perangkat WASAPI Render (Monitor headset / VB-Cable).
pub struct WasapiOutputSink {
    device_id: Option<String>,
    label: String,
    role: AudioRole,
    sample_rate: u32,
}

impl WasapiOutputSink {
    pub fn new(device_id: Option<String>, label: impl Into<String>, role: AudioRole) -> Self {
        Self {
            device_id,
            label: label.into(),
            role,
            sample_rate: TARGET_SAMPLE_RATE,
        }
    }
}

impl VirtualOutputSink for WasapiOutputSink {
    fn name(&self) -> &str {
        &self.label
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn channels(&self) -> u16 {
        2
    }

    fn run(
        &mut self,
        consumer: &mut rtrb::Consumer<StereoFrame>,
        mut control: OutputLoopContext<'_>,
    ) -> Result<(), EngineError> {
        ensure_com_mta();

        while !control.stop_flag.load(Ordering::Acquire) {
            match self.run_session(consumer, &mut control) {
                Ok(()) => break,
                Err(code) => {
                    control.connected.store(false, Ordering::Release);
                    push_audio_event(
                        control.log_tx,
                        AudioLogEvent::StreamError {
                            role: self.role,
                            code,
                        },
                    );
                    if control.stop_flag.load(Ordering::Acquire) {
                        break;
                    }
                    push_audio_event(
                        control.log_tx,
                        AudioLogEvent::Reconnecting { role: self.role },
                    );
                    sleep_interruptible(Duration::from_millis(500), control.stop_flag);
                }
            }
        }

        control.connected.store(false, Ordering::Release);
        push_audio_event(
            control.log_tx,
            AudioLogEvent::StreamStopped { role: self.role },
        );
        Ok(())
    }
}

impl WasapiOutputSink {
    fn run_session(
        &self,
        consumer: &mut rtrb::Consumer<StereoFrame>,
        control: &mut OutputLoopContext<'_>,
    ) -> Result<(), i32> {
        let enumerator = DeviceEnumerator::new().map_err(|e| wasapi_err_code(&e))?;
        let device = match &self.device_id {
            Some(id) => enumerator
                .get_device(id)
                .map_err(|e| wasapi_err_code(&e))?,
            None => enumerator
                .get_default_device_for_role(Direction::Render, Role::Console)
                .map_err(|e| wasapi_err_code(&e))?,
        };

        if device.get_state().map_err(|e| wasapi_err_code(&e))? != DeviceState::Active {
            return Err(-2);
        }

        let mut audio_client = device.get_iaudioclient().map_err(|e| wasapi_err_code(&e))?;
        apply_render_properties(&audio_client);

        let mix_format = audio_client
            .get_mixformat()
            .map_err(|e| wasapi_err_code(&e))?;
        let native_rate = mix_format.get_samplespersec().max(8_000);
        let native_channels = mix_format.get_nchannels() as usize;
        let is_native_f32 = mix_format.get_subformat().ok() == Some(SampleType::Float)
            && mix_format.get_bitspersample() == 32
            && native_channels >= 2;
        let (def_time, min_time) = audio_client
            .get_device_period()
            .map_err(|e| wasapi_err_code(&e))?;

        // 1. Jalur utama: IAudioClient3 low-latency shared mode memakai format native float
        //    (memangkas periode render 10 ms bawaan Windows ke 2.7–5 ms & bebas resampling Windows).
        let mut actual_rate = native_rate;
        let mut render_channels = native_channels.max(2);
        let mut actual_period_frames =
            ((def_time.max(10_000) as u64 * native_rate as u64) / 10_000_000).max(128) as u32;
        let mut used_format: Option<WaveFormat> = None;

        if is_native_f32
            && let Ok(periods) = audio_client.get_shared_mode_engine_period(&mix_format)
        {
            let chosen_period = control
                .buffer_mode
                .choose_shared_engine_period(periods, native_rate);
            if audio_client
                .initialize_shared_audio_stream(&mix_format, TimingMode::Events, chosen_period)
                .is_ok()
            {
                actual_period_frames = chosen_period;
                used_format = Some(mix_format.clone());
            }
        }

        // 2. Fallback aman: IAudioClient standar pada sample rate native tanpa autoconvert,
        //    lalu fallback universal 48 kHz + autoconvert bila driver tidak cocok.
        let used_format = if let Some(fmt) = used_format {
            fmt
        } else {
            render_channels = 2;
            let requested_hns =
                (control.buffer_mode.wasapi_buffer_ms() as i64 * 10_000).max(min_time);
            let buffer_duration_hns = if control.buffer_mode == BufferMode::LowLatency {
                requested_hns
            } else {
                requested_hns.max(def_time)
            };

            audio_client = device.get_iaudioclient().map_err(|e| wasapi_err_code(&e))?;
            apply_render_properties(&audio_client);

            let native_fmt =
                WaveFormat::new(32, 32, SampleType::Float, native_rate as usize, 2, None);
            let no_conv = StreamMode::EventsShared {
                autoconvert: false,
                buffer_duration_hns,
            };
            if audio_client
                .initialize_client(&native_fmt, Direction::Render, no_conv, None)
                .is_ok()
            {
                actual_rate = native_rate;
                native_fmt
            } else {
                actual_rate = self.sample_rate;
                actual_period_frames =
                    ((def_time.max(10_000) as u64 * actual_rate as u64) / 10_000_000).max(128)
                        as u32;
                audio_client = device.get_iaudioclient().map_err(|e| wasapi_err_code(&e))?;
                apply_render_properties(&audio_client);
                let conv_fmt =
                    WaveFormat::new(32, 32, SampleType::Float, actual_rate as usize, 2, None);
                let conv_mode = StreamMode::EventsShared {
                    autoconvert: true,
                    buffer_duration_hns,
                };
                audio_client
                    .initialize_client(&conv_fmt, Direction::Render, conv_mode, None)
                    .map_err(|e| wasapi_err_code(&e))?;
                conv_fmt
            }
        };

        let bytes_per_frame = used_format.get_blockalign() as usize;
        let h_event = audio_client
            .set_get_eventhandle()
            .map_err(|e| wasapi_err_code(&e))?;
        let buffer_frame_count = audio_client
            .get_buffer_size()
            .map_err(|e| wasapi_err_code(&e))? as usize;
        let render_client = audio_client
            .get_audiorenderclient()
            .map_err(|e| wasapi_err_code(&e))?;

        // Pre-allocate seluruh buffer kerja & resampler sebelum masuk loop real-time.
        let mut scratch_bytes = vec![0u8; buffer_frame_count * bytes_per_frame];
        let mut scratch_frames = vec![StereoFrame::default(); buffer_frame_count];

        // Konversi periode hardware ke ekuivalen 48 kHz untuk target cadangan ring buffer.
        let period_at_48k = ((actual_period_frames as u64 * TARGET_SAMPLE_RATE as u64)
            / actual_rate.max(8_000) as u64) as u32;
        let target_fill_frames = control.buffer_mode.adaptive_ring_frames(
            false,
            period_at_48k,
            TARGET_SAMPLE_RATE,
        );
        let mut resampler = AdaptiveRingResampler::new(
            TARGET_SAMPLE_RATE,
            actual_rate,
            buffer_frame_count.max(512),
            target_fill_frames,
        );

        let _mmcss = match MmcssGuard::enter_pro_audio() {
            Ok(guard) => Some(guard),
            Err(code) => {
                push_audio_event(
                    control.log_tx,
                    AudioLogEvent::MmcssFailed {
                        role: self.role,
                        code,
                    },
                );
                None
            }
        };

        // Isi awal seminimal mungkin (1 periode hardware saja, bukan memenuhi seluruh buffer driver)
        // agar jeda awal render tidak terkunci panjang.
        let avail_prefill = audio_client
            .get_available_space_in_frames()
            .map_err(|e| wasapi_err_code(&e))? as usize;
        let prefill_frames = (actual_period_frames as usize)
            .min(avail_prefill)
            .min(buffer_frame_count);
        let prefill_bytes = prefill_frames * bytes_per_frame;
        if prefill_bytes > 0 {
            scratch_bytes[..prefill_bytes].fill(0);
            render_client
                .write_to_device(&scratch_bytes[..prefill_bytes], None)
                .map_err(|e| wasapi_err_code(&e))?;
        }

        // Kosongkan sisa data usang sebelum memulai stream.
        let stale = consumer.slots();
        if stale > 0
            && let Ok(chunk) = consumer.read_chunk(stale)
        {
            chunk.commit_all();
        }

        audio_client
            .start_stream()
            .map_err(|e| wasapi_err_code(&e))?;

        control.connected.store(true, Ordering::Release);
        push_audio_event(
            control.log_tx,
            AudioLogEvent::StreamStarted {
                role: self.role,
                sample_rate: actual_rate,
                channels: render_channels as u16,
            },
        );

        let mut consecutive_timeouts = 0u32;
        let mut was_active = false;
        let mut had_audio_once = false;

        loop {
            if control.stop_flag.load(Ordering::Acquire) {
                let _ = audio_client.stop_stream();
                return Ok(());
            }

            match h_event.wait_for_event(100) {
                Ok(()) => consecutive_timeouts = 0,
                Err(WasapiError::EventTimeout) => {
                    consecutive_timeouts += 1;
                    if consecutive_timeouts >= 20 {
                        if device.get_state().ok() != Some(DeviceState::Active) {
                            let _ = audio_client.stop_stream();
                            push_audio_event(
                                control.log_tx,
                                AudioLogEvent::DeviceDisconnected { role: self.role },
                            );
                            return Err(-3);
                        }
                        consecutive_timeouts = 0;
                    }
                    continue;
                }
                Err(e) => {
                    let _ = audio_client.stop_stream();
                    return Err(wasapi_err_code(&e));
                }
            }

            let available_frames = audio_client
                .get_available_space_in_frames()
                .map_err(|e| wasapi_err_code(&e))? as usize;
            if available_frames == 0 {
                continue;
            }
            let frames_to_write = available_frames.min(buffer_frame_count);
            let bytes_to_write = frames_to_write * bytes_per_frame;

            let needs_audio = control.needs_audio.load(Ordering::Relaxed);
            if !needs_audio {
                // Bypass total: jangan jalankan resampler saat monitor OFF atau panik-mute.
                if was_active {
                    resampler.reset();
                    was_active = false;
                    had_audio_once = false;
                }
                let avail = consumer.slots();
                if avail > 0
                    && let Ok(chunk) = consumer.read_chunk(avail)
                {
                    chunk.commit_all();
                }
                scratch_bytes[..bytes_to_write].fill(0);
                if let Err(e) = render_client.write_to_device(&scratch_bytes[..bytes_to_write], None)
                {
                    let _ = audio_client.stop_stream();
                    return Err(wasapi_err_code(&e));
                }
                continue;
            }

            was_active = true;
            match resampler.pull_frames(consumer, &mut scratch_frames[..frames_to_write]) {
                PullStatus::Ok => {
                    had_audio_once = true;
                }
                PullStatus::Priming => {}
                PullStatus::Underrun(missing) => {
                    if had_audio_once {
                        control
                            .underrun_count
                            .fetch_add(missing as u64, Ordering::Relaxed);
                        push_audio_event(
                            control.log_tx,
                            AudioLogEvent::Underrun {
                                role: self.role,
                                missing_frames: missing as u32,
                            },
                        );
                    }
                }
                PullStatus::OverrunDropped(dropped) => {
                    control
                        .overrun_count
                        .fetch_add(dropped as u64, Ordering::Relaxed);
                    push_audio_event(
                        control.log_tx,
                        AudioLogEvent::Overrun {
                            role: self.role,
                            dropped_frames: dropped as u32,
                        },
                    );
                }
            }

            for (i, &frame) in scratch_frames[..frames_to_write].iter().enumerate() {
                let offset = i * bytes_per_frame;
                write_stereo_into_channels(
                    &mut scratch_bytes[offset..offset + bytes_per_frame],
                    frame,
                    render_channels,
                );
            }

            if let Err(e) = render_client.write_to_device(&scratch_bytes[..bytes_to_write], None) {
                let _ = audio_client.stop_stream();
                return Err(wasapi_err_code(&e));
            }
        }
    }
}

/// Sink simulasi ringan saat VB-Cable belum dipasang di komputer pengguna.
/// Tetap menguras antrean agar mixer tidak penuh tanpa mengeluarkan suara ganda.
pub struct PacedNullOutputSink {
    label: String,
}

impl PacedNullOutputSink {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
        }
    }
}

impl VirtualOutputSink for PacedNullOutputSink {
    fn name(&self) -> &str {
        &self.label
    }

    fn sample_rate(&self) -> u32 {
        TARGET_SAMPLE_RATE
    }

    fn channels(&self) -> u16 {
        2
    }

    fn run(
        &mut self,
        consumer: &mut rtrb::Consumer<StereoFrame>,
        control: OutputLoopContext<'_>,
    ) -> Result<(), EngineError> {
        control.connected.store(false, Ordering::Release);
        while !control.stop_flag.load(Ordering::Acquire) {
            let avail = consumer.slots();
            if avail > 0
                && let Ok(chunk) = consumer.read_chunk(avail)
            {
                chunk.commit_all();
            }
            thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }
}

/// Implementasi dummy [`VirtualOutputSink`] untuk pengujian unit tanpa perangkat keras audio.
pub struct NullOutputSink {
    pub frames_consumed: usize,
    pub sample_rate: u32,
    pub max_frames: Option<usize>,
}

impl NullOutputSink {
    pub fn new(sample_rate: u32, max_frames: Option<usize>) -> Self {
        Self {
            frames_consumed: 0,
            sample_rate,
            max_frames,
        }
    }
}

impl VirtualOutputSink for NullOutputSink {
    fn name(&self) -> &str {
        "NullOutputSink"
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn channels(&self) -> u16 {
        2
    }

    fn run(
        &mut self,
        consumer: &mut rtrb::Consumer<StereoFrame>,
        control: OutputLoopContext<'_>,
    ) -> Result<(), EngineError> {
        control.connected.store(true, Ordering::Release);
        while !control.stop_flag.load(Ordering::Acquire) {
            let avail = consumer.slots();
            if avail > 0
                && let Ok(chunk) = consumer.read_chunk(avail)
            {
                self.frames_consumed += avail;
                chunk.commit_all();
                if let Some(limit) = self.max_frames
                    && self.frames_consumed >= limit
                {
                    break;
                }
            } else {
                thread::sleep(Duration::from_millis(5));
            }
        }
        control.connected.store(false, Ordering::Release);
        Ok(())
    }
}

/// Mengatur properti stream WASAPI Render ke `GameChat` + `Raw` (bypass APO tambahan Windows
/// yang sering menambah jeda 15–40 ms) dengan fallback aman bila endpoint menolak `Raw`.
fn apply_render_properties(audio_client: &AudioClient) {
    let raw_props = AudioClientProperties::new()
        .set_category(StreamCategory::GameChat)
        .set_option(StreamOption::Raw);
    if audio_client.set_properties(raw_props).is_err() {
        let base_props = AudioClientProperties::new().set_category(StreamCategory::GameChat);
        let _ = audio_client.set_properties(base_props);
    }
}

#[inline]
fn write_stereo_into_channels(dst: &mut [u8], frame: StereoFrame, channels: usize) {
    dst[0..4].copy_from_slice(&frame.l.to_le_bytes());
    dst[4..8].copy_from_slice(&frame.r.to_le_bytes());
    if channels > 2 {
        dst[8..].fill(0);
    }
}

#[inline]
fn write_stereo_frame_bytes(dst: &mut [u8], frame: StereoFrame) {
    dst[0..4].copy_from_slice(&frame.l.to_le_bytes());
    dst[4..8].copy_from_slice(&frame.r.to_le_bytes());
}

#[inline]
pub(crate) fn wasapi_err_code(err: &WasapiError) -> i32 {
    match err {
        WasapiError::Windows(e) | WasapiError::RegisterNotifications(e) => e.code().0,
        _ => -1,
    }
}

pub(crate) fn sleep_interruptible(duration: Duration, stop_flag: &AtomicBool) {
    let step = Duration::from_millis(50);
    let mut elapsed = Duration::ZERO;
    while elapsed < duration {
        if stop_flag.load(Ordering::Acquire) {
            break;
        }
        let chunk = step.min(duration - elapsed);
        thread::sleep(chunk);
        elapsed += chunk;
    }
}

/// Memutar buffer stereo `48000 Hz` satu kali ke perangkat output tertentu (untuk pratinjau tes).
pub fn play_stereo_preview_once(
    device_id: Option<&str>,
    frames: &[StereoFrame],
) -> Result<(), EngineError> {
    if frames.is_empty() {
        return Ok(());
    }
    ensure_com_mta();
    let enumerator = DeviceEnumerator::new()?;
    let device = match device_id {
        Some(id) => enumerator.get_device(id)?,
        None => enumerator.get_default_device_for_role(Direction::Render, Role::Console)?,
    };
    let mut audio_client = device.get_iaudioclient()?;
    let desired_format =
        WaveFormat::new(32, 32, SampleType::Float, TARGET_SAMPLE_RATE as usize, 2, None);
    let bytes_per_frame = desired_format.get_blockalign() as usize;
    let (def_time, _min_time) = audio_client.get_device_period()?;
    let mode = StreamMode::EventsShared {
        autoconvert: true,
        buffer_duration_hns: def_time,
    };
    audio_client.initialize_client(&desired_format, Direction::Render, mode, None)?;
    let h_event = audio_client.set_get_eventhandle()?;
    let buffer_frame_count = audio_client.get_buffer_size()? as usize;
    let render_client = audio_client.get_audiorenderclient()?;

    let mut scratch = vec![0u8; buffer_frame_count * bytes_per_frame];
    let mut pos = 0usize;

    let prefill = (audio_client.get_available_space_in_frames()? as usize).min(buffer_frame_count);
    let count = prefill.min(frames.len());
    for (i, &f) in frames[..count].iter().enumerate() {
        write_stereo_frame_bytes(&mut scratch[i * 8..i * 8 + 8], f);
    }
    scratch[count * 8..prefill * 8].fill(0);
    render_client.write_to_device(&scratch[..prefill * 8], None)?;
    pos += count;

    audio_client.start_stream()?;
    let mut tail_silence = 0usize;
    while tail_silence < buffer_frame_count {
        if h_event.wait_for_event(500).is_err() {
            break;
        }
        let avail = (audio_client.get_available_space_in_frames()? as usize).min(buffer_frame_count);
        if avail == 0 {
            continue;
        }
        if pos < frames.len() {
            let take = avail.min(frames.len() - pos);
            for (i, &f) in frames[pos..pos + take].iter().enumerate() {
                write_stereo_frame_bytes(&mut scratch[i * 8..i * 8 + 8], f);
            }
            if take < avail {
                scratch[take * 8..avail * 8].fill(0);
                tail_silence += avail - take;
            }
            pos += take;
        } else {
            scratch[..avail * 8].fill(0);
            tail_silence += avail;
        }
        render_client.write_to_device(&scratch[..avail * 8], None)?;
    }
    let _ = audio_client.stop_stream();
    Ok(())
}
