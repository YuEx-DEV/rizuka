use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use wasapi::{
    AudioClient, AudioClientProperties, DeviceEnumerator, DeviceState, Direction, Role, SampleType,
    StreamCategory, StreamMode, StreamOption, TimingMode, WasapiError, WaveFormat,
};

use crate::TARGET_SAMPLE_RATE;
use crate::buffer_mode::BufferMode;
use crate::device::ensure_com_mta;
use crate::logger::{AudioLogEvent, AudioLogProducer, AudioRole, push_audio_event};
use crate::mixer::EngineTelemetry;
use crate::mmcss::MmcssGuard;
use crate::virtual_out::{StereoFrame, sleep_interruptible, wasapi_err_code};

/// Konteks bersama yang dipakai oleh worker capture audio (IN 1 Mic).
pub struct CaptureLoopContext {
    pub role: AudioRole,
    pub device_id: Option<String>,
    pub buffer_mode: BufferMode,
    pub stop_flag: Arc<AtomicBool>,
    pub telemetry: Arc<EngineTelemetry>,
    pub actual_sample_rate: Arc<AtomicU32>,
    pub actual_period_frames: Arc<AtomicU32>,
    pub stream_epoch: Arc<AtomicU64>,
}

/// Menjalankan loop penangkapan WASAPI dengan auto-reconnect hingga `stop_flag` aktif.
pub fn run_capture_loop(
    ctx: CaptureLoopContext,
    audio_tx: &mut rtrb::Producer<StereoFrame>,
    log_tx: &mut AudioLogProducer,
) {
    ensure_com_mta();

    while !ctx.stop_flag.load(Ordering::Acquire) {
        match run_capture_session(&ctx, audio_tx, log_tx) {
            Ok(()) => break,
            Err(code) => {
                ctx.telemetry.mic_connected.store(false, Ordering::Release);
                push_audio_event(
                    log_tx,
                    AudioLogEvent::StreamError {
                        role: ctx.role,
                        code,
                    },
                );
                if ctx.stop_flag.load(Ordering::Acquire) {
                    break;
                }
                push_audio_event(log_tx, AudioLogEvent::Reconnecting { role: ctx.role });
                sleep_interruptible(Duration::from_millis(500), &ctx.stop_flag);
            }
        }
    }

    ctx.telemetry.mic_connected.store(false, Ordering::Release);
    push_audio_event(log_tx, AudioLogEvent::StreamStopped { role: ctx.role });
}

fn run_capture_session(
    ctx: &CaptureLoopContext,
    audio_tx: &mut rtrb::Producer<StereoFrame>,
    log_tx: &mut AudioLogProducer,
) -> Result<(), i32> {
    let enumerator = DeviceEnumerator::new().map_err(|e| wasapi_err_code(&e))?;
    let device = match &ctx.device_id {
        Some(id) => enumerator
            .get_device(id)
            .map_err(|e| wasapi_err_code(&e))?,
        None => enumerator
            .get_default_device_for_role(Direction::Capture, Role::Console)
            .map_err(|e| wasapi_err_code(&e))?,
    };

    if device.get_state().map_err(|e| wasapi_err_code(&e))? != DeviceState::Active {
        return Err(-2);
    }

    let mut audio_client = device.get_iaudioclient().map_err(|e| wasapi_err_code(&e))?;
    apply_capture_properties(&audio_client);

    let mix_format = audio_client
        .get_mixformat()
        .map_err(|e| wasapi_err_code(&e))?;
    let native_rate = mix_format.get_samplespersec().max(8_000);
    let native_channels = mix_format.get_nchannels().max(1) as usize;
    let is_native_f32 = mix_format.get_subformat().ok() == Some(SampleType::Float)
        && mix_format.get_bitspersample() == 32;

    let (def_time, min_time) = audio_client
        .get_device_period()
        .map_err(|e| wasapi_err_code(&e))?;

    // 1. Jalur utama terbaik: IAudioClient3 low-latency shared mode memakai format native float
    //    (tanpa resampling ganda Windows & periode hardware sekecil 2.7–5 ms bila driver mendukung).
    let mut actual_rate = native_rate;
    let mut capture_channels = native_channels;
    let mut actual_period_frames =
        ((def_time.max(10_000) as u64 * native_rate as u64) / 10_000_000).max(128) as u32;
    let mut used_format: Option<WaveFormat> = None;

    if is_native_f32
        && let Ok(periods) = audio_client.get_shared_mode_engine_period(&mix_format)
    {
        let chosen_period = ctx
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

    // 2. Fallback aman: IAudioClient standar pada sample rate native tanpa autoconvert terlebih dulu,
    //    baru fallback universal 48 kHz + autoconvert bila driver menolak format native.
    let used_format = if let Some(fmt) = used_format {
        fmt
    } else {
        let fallback_ch = if native_channels <= 1 { 1 } else { 2 };
        capture_channels = fallback_ch;
        let requested_hns = (ctx.buffer_mode.wasapi_buffer_ms() as i64 * 10_000).max(min_time);
        let buffer_duration_hns = if ctx.buffer_mode == BufferMode::LowLatency {
            requested_hns
        } else {
            requested_hns.max(def_time)
        };

        audio_client = device.get_iaudioclient().map_err(|e| wasapi_err_code(&e))?;
        apply_capture_properties(&audio_client);

        let native_fmt = WaveFormat::new(
            32,
            32,
            SampleType::Float,
            native_rate as usize,
            fallback_ch,
            None,
        );
        let no_conv = StreamMode::EventsShared {
            autoconvert: false,
            buffer_duration_hns,
        };
        if audio_client
            .initialize_client(&native_fmt, Direction::Capture, no_conv, None)
            .is_ok()
        {
            actual_rate = native_rate;
            native_fmt
        } else {
            actual_rate = TARGET_SAMPLE_RATE;
            actual_period_frames =
                ((def_time.max(10_000) as u64 * TARGET_SAMPLE_RATE as u64) / 10_000_000).max(128)
                    as u32;
            audio_client = device.get_iaudioclient().map_err(|e| wasapi_err_code(&e))?;
            apply_capture_properties(&audio_client);
            let conv_fmt = WaveFormat::new(
                32,
                32,
                SampleType::Float,
                TARGET_SAMPLE_RATE as usize,
                fallback_ch,
                None,
            );
            let conv_mode = StreamMode::EventsShared {
                autoconvert: true,
                buffer_duration_hns,
            };
            audio_client
                .initialize_client(&conv_fmt, Direction::Capture, conv_mode, None)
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
    let capture_client = audio_client
        .get_audiocaptureclient()
        .map_err(|e| wasapi_err_code(&e))?;

    let max_scratch_frames = (buffer_frame_count * 4).max(4096);
    let mut scratch_bytes = vec![0u8; max_scratch_frames * bytes_per_frame];
    let mut scratch_frames = vec![StereoFrame::default(); max_scratch_frames];

    let _mmcss = match MmcssGuard::enter_pro_audio() {
        Ok(guard) => Some(guard),
        Err(code) => {
            push_audio_event(
                log_tx,
                AudioLogEvent::MmcssFailed {
                    role: ctx.role,
                    code,
                },
            );
            None
        }
    };

    ctx.actual_sample_rate.store(actual_rate, Ordering::Release);
    ctx.actual_period_frames
        .store(actual_period_frames, Ordering::Release);
    ctx.stream_epoch.fetch_add(1, Ordering::Release);

    audio_client
        .start_stream()
        .map_err(|e| wasapi_err_code(&e))?;

    ctx.telemetry.mic_connected.store(true, Ordering::Release);
    push_audio_event(
        log_tx,
        AudioLogEvent::StreamStarted {
            role: ctx.role,
            sample_rate: actual_rate,
            channels: capture_channels as u16,
        },
    );

    let mut consecutive_timeouts = 0u32;

    loop {
        if ctx.stop_flag.load(Ordering::Acquire) {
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
                            log_tx,
                            AudioLogEvent::DeviceDisconnected { role: ctx.role },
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

        while let Some(next_frames) = capture_client
            .get_next_packet_size()
            .map_err(|e| wasapi_err_code(&e))?
        {
            if next_frames == 0 {
                break;
            }

            let packet_frames = (next_frames as usize).min(max_scratch_frames);
            let byte_len = packet_frames * bytes_per_frame;
            let (read_frames, _info) = capture_client
                .read_from_device(&mut scratch_bytes[..byte_len])
                .map_err(|e| wasapi_err_code(&e))?;

            let frames = read_frames as usize;
            if frames == 0 {
                continue;
            }

            bytes_to_stereo_frames(
                &scratch_bytes[..frames * bytes_per_frame],
                capture_channels,
                &mut scratch_frames[..frames],
            );

            let writable = audio_tx.slots().min(frames);
            if writable > 0
                && let Ok(mut chunk) = audio_tx.write_chunk(writable)
            {
                let (first, second) = chunk.as_mut_slices();
                let first_len = first.len();
                first.copy_from_slice(&scratch_frames[..first_len]);
                if !second.is_empty() {
                    second.copy_from_slice(&scratch_frames[first_len..writable]);
                }
                chunk.commit_all();
            }

            if writable < frames {
                let dropped = (frames - writable) as u32;
                ctx.telemetry
                    .overrun_count
                    .fetch_add(dropped as u64, Ordering::Relaxed);
                push_audio_event(
                    log_tx,
                    AudioLogEvent::Overrun {
                        role: ctx.role,
                        dropped_frames: dropped,
                    },
                );
            }
        }
    }
}

/// Mengatur properti stream WASAPI ke mode `GameChat` + `Raw` (bypass APO/efek tambahan Windows)
/// untuk memangkas delay tersembunyi & menjaga kejernihan mic; diam-diam fallback bila driver menolak.
fn apply_capture_properties(audio_client: &AudioClient) {
    let raw_props = AudioClientProperties::new()
        .set_category(StreamCategory::GameChat)
        .set_option(StreamOption::Raw);
    if audio_client.set_properties(raw_props).is_err() {
        let base_props = AudioClientProperties::new().set_category(StreamCategory::GameChat);
        let _ = audio_client.set_properties(base_props);
    }
}

/// Mengonversi byte mentah `f32` (1 atau 2+ kanal) ke [`StereoFrame`] tanpa alokasi.
#[inline]
pub fn bytes_to_stereo_frames(bytes: &[u8], channels: usize, out: &mut [StereoFrame]) {
    if channels <= 1 {
        for (&src, dst) in bytes.as_chunks::<4>().0.iter().zip(out.iter_mut()) {
            let s = f32::from_le_bytes(src);
            *dst = StereoFrame { l: s, r: s };
        }
    } else {
        let frame_bytes = channels * 4;
        for (src, dst) in bytes.chunks_exact(frame_bytes).zip(out.iter_mut()) {
            let l = f32::from_le_bytes([src[0], src[1], src[2], src[3]]);
            let r = f32::from_le_bytes([src[4], src[5], src[6], src[7]]);
            *dst = StereoFrame { l, r };
        }
    }
}
