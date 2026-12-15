use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rizuka_dsp::{MicDspChain, NoiseCancelMode, VoicePreset};
use rizuka_soundboard::{
    SoundClip, SoundPlayMode, SoundboardController, SoundboardError, SoundboardPlayState,
    SoundboardPlayer, create_soundboard_pair, decode_audio_bytes, decode_audio_file,
};

use crate::TARGET_SAMPLE_RATE;
use crate::app_capture::AppLoopbackHandle;
use crate::buffer_mode::BufferMode;
use crate::capture::{CaptureLoopContext, run_capture_loop};
use crate::error::EngineError;
use crate::logger::{AudioLogEvent, AudioLogProducer, AudioRole, EngineLogger, push_audio_event};
use crate::mixer::{EngineTelemetry, MixerParams, MixerProcessor};
use crate::mmcss::{HighResPeriodicTimer, MmcssGuard};
use crate::resampler::{AdaptiveRingResampler, PullStatus};
use crate::virtual_out::{
    OutputLoopContext, PacedNullOutputSink, StereoFrame, VirtualOutputSink, WasapiOutputSink,
};

/// Konfigurasi perangkat & penyangga untuk [`RizukaEngine`].
#[derive(Clone, Debug)]
pub struct EngineConfig {
    pub mic_device_id: Option<String>,
    pub monitor_device_id: Option<String>,
    pub monitor_label: String,
    pub virtual_device_id: Option<String>,
    pub virtual_label: String,
    pub buffer_mode: BufferMode,
    pub selected_app_exes: Vec<String>,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            mic_device_id: None,
            monitor_device_id: None,
            monitor_label: "Headset Monitor".to_string(),
            virtual_device_id: None,
            virtual_label: "Mic Virtual".to_string(),
            buffer_mode: BufferMode::Balanced,
            selected_app_exes: Vec::new(),
        }
    }
}

/// Waktu diam sebelum klip soundboard berukuran besar (`deferred`) dibebaskan dari RAM.
const DEFERRED_IDLE_EVICT: Duration = Duration::from_secs(12);

#[derive(Clone)]
struct StoredPadClip {
    samples: SoundClip,
    gain: f32,
    mode: SoundPlayMode,
}

struct DeferredPadMeta {
    path: PathBuf,
    gain: f32,
    mode: SoundPlayMode,
    loading: bool,
    last_active: Instant,
}

/// Penyimpan daftar klip soundboard di RAM agar tetap utuh saat mesin restart,
/// plus metadata lazy-load untuk file audio raksasa agar RAM idle tetap sangat ringan.
#[derive(Default)]
pub struct SoundboardBank {
    controller: Option<SoundboardController>,
    clips: BTreeMap<u32, StoredPadClip>,
    deferred: BTreeMap<u32, DeferredPadMeta>,
    generation: u64,
}

impl SoundboardBank {
    fn attach_controller(&mut self, mut ctrl: SoundboardController) {
        for (&slot_id, clip) in &self.clips {
            ctrl.upsert_slot(slot_id, Arc::clone(&clip.samples), clip.gain, clip.mode);
        }
        self.controller = Some(ctrl);
    }

    fn detach_controller(&mut self) {
        if let Some(mut ctrl) = self.controller.take() {
            ctrl.collect_garbage();
        }
    }
}

/// Pegangan aman lintas-thread untuk memicu, memuat, dan mengatur soundboard
/// tanpa perlu mengunci `Mutex<RizukaEngine>` dari UI maupun thread boot/hotkey.
#[derive(Clone)]
pub struct SoundboardTrigger {
    bank: Arc<Mutex<SoundboardBank>>,
}

impl SoundboardTrigger {
    pub fn is_slot_loaded(&self, slot_id: u32) -> bool {
        self.bank
            .lock()
            .map(|b| b.clips.contains_key(&slot_id))
            .unwrap_or(false)
    }

    /// Mendaftarkan berkas audio berukuran besar untuk dimuat on-demand saat pad dipicu,
    /// tanpa membebani RAM maupun CPU saat aplikasi baru dibuka.
    pub fn register_deferred_file(
        &self,
        slot_id: u32,
        path: PathBuf,
        gain: f32,
        mode: SoundPlayMode,
    ) {
        if let Ok(mut bank) = self.bank.lock() {
            bank.clips.remove(&slot_id);
            if let Some(ref mut ctrl) = bank.controller {
                ctrl.remove_slot(slot_id);
            }
            bank.deferred.insert(
                slot_id,
                DeferredPadMeta {
                    path,
                    gain,
                    mode,
                    loading: false,
                    last_active: Instant::now(),
                },
            );
        }
    }

    /// Menandai pad besar yang sudah terlanjur ada di RAM (misal baru di-drop) agar otomatis
    /// dibebaskan dari RAM setelah diam beberapa detik usai selesai diputar.
    pub fn mark_deferred_path(&self, slot_id: u32, path: PathBuf, gain: f32, mode: SoundPlayMode) {
        if let Ok(mut bank) = self.bank.lock() {
            bank.deferred.insert(
                slot_id,
                DeferredPadMeta {
                    path,
                    gain,
                    mode,
                    loading: false,
                    last_active: Instant::now(),
                },
            );
        }
    }

    pub fn trigger_pad(&self, slot_id: u32) {
        let lazy_req = if let Ok(mut bank) = self.bank.lock() {
            if bank.clips.contains_key(&slot_id) {
                if let Some(meta) = bank.deferred.get_mut(&slot_id) {
                    meta.last_active = Instant::now();
                }
                if let Some(ref mut ctrl) = bank.controller {
                    ctrl.trigger_slot(slot_id);
                }
                None
            } else if let Some(meta) = bank.deferred.get_mut(&slot_id) {
                if meta.loading {
                    None
                } else {
                    meta.loading = true;
                    meta.last_active = Instant::now();
                    Some((meta.path.clone(), bank.generation))
                }
            } else {
                None
            }
        } else {
            None
        };

        if let Some((path, start_gen)) = lazy_req {
            let bank_arc = Arc::clone(&self.bank);
            let _ = thread::Builder::new()
                .name("rizuka-sb-lazy".to_string())
                .spawn(move || {
                    let decoded = decode_audio_file(&path, TARGET_SAMPLE_RATE);
                    if let Ok(mut bank) = bank_arc.lock() {
                        let meta_params = if let Some(meta) = bank.deferred.get_mut(&slot_id) {
                            meta.loading = false;
                            meta.last_active = Instant::now();
                            Some((meta.gain, meta.mode))
                        } else {
                            None
                        };
                        if let (Ok(clip), Some((gain, mode))) = (decoded, meta_params) {
                            let should_play = bank.generation == start_gen;
                            bank.clips.insert(
                                slot_id,
                                StoredPadClip {
                                    samples: Arc::clone(&clip),
                                    gain,
                                    mode,
                                },
                            );
                            if let Some(ref mut ctrl) = bank.controller {
                                ctrl.upsert_slot(slot_id, clip, gain, mode);
                                if should_play {
                                    ctrl.trigger_slot(slot_id);
                                }
                            }
                        }
                    }
                });
        }
    }

    pub fn stop_all(&self) {
        if let Ok(mut bank) = self.bank.lock() {
            bank.generation = bank.generation.wrapping_add(1);
            if let Some(ref mut ctrl) = bank.controller {
                ctrl.stop_all();
            }
        }
    }

    pub fn load_pcm(&self, slot_id: u32, samples: SoundClip, gain: f32, mode: SoundPlayMode) {
        if let Ok(mut bank) = self.bank.lock() {
            bank.clips.insert(
                slot_id,
                StoredPadClip {
                    samples: Arc::clone(&samples),
                    gain,
                    mode,
                },
            );
            if let Some(ref mut ctrl) = bank.controller {
                ctrl.upsert_slot(slot_id, samples, gain, mode);
            }
        }
    }

    pub fn load_file(
        &self,
        slot_id: u32,
        path: &Path,
        gain: f32,
        mode: SoundPlayMode,
    ) -> Result<f32, SoundboardError> {
        let decoded = decode_audio_file(path, TARGET_SAMPLE_RATE)?;
        let duration_secs = decoded.len() as f32 / TARGET_SAMPLE_RATE as f32;
        self.load_pcm(slot_id, decoded, gain, mode);
        Ok(duration_secs)
    }

    pub fn update_pad(&self, slot_id: u32, gain: f32, mode: SoundPlayMode) {
        if let Ok(mut bank) = self.bank.lock() {
            if let Some(clip) = bank.clips.get_mut(&slot_id) {
                clip.gain = gain;
                clip.mode = mode;
            }
            if let Some(meta) = bank.deferred.get_mut(&slot_id) {
                meta.gain = gain;
                meta.mode = mode;
            }
            if let Some(ref mut ctrl) = bank.controller {
                ctrl.update_slot_params(slot_id, gain, mode);
            }
        }
    }

    pub fn remove_pad(&self, slot_id: u32) {
        if let Ok(mut bank) = self.bank.lock() {
            bank.generation = bank.generation.wrapping_add(1);
            bank.clips.remove(&slot_id);
            bank.deferred.remove(&slot_id);
            if let Some(ref mut ctrl) = bank.controller {
                ctrl.remove_slot(slot_id);
            }
        }
    }

    pub fn collect_garbage(&self) {
        if let Ok(mut bank) = self.bank.lock() {
            if let Some(ref mut ctrl) = bank.controller {
                ctrl.collect_garbage();
            }
            let now = Instant::now();
            let mut to_evict = Vec::new();
            let SoundboardBank {
                ref controller,
                ref clips,
                ref mut deferred,
                ..
            } = *bank;
            for (&slot_id, meta) in deferred.iter_mut() {
                if !clips.contains_key(&slot_id) || meta.loading {
                    continue;
                }
                let playing = controller
                    .as_ref()
                    .is_some_and(|c| c.is_slot_playing(slot_id));
                if playing {
                    meta.last_active = now;
                } else if now.saturating_duration_since(meta.last_active) >= DEFERRED_IDLE_EVICT {
                    to_evict.push(slot_id);
                }
            }
            for slot_id in to_evict {
                bank.clips.remove(&slot_id);
                if let Some(ref mut ctrl) = bank.controller {
                    ctrl.remove_slot(slot_id);
                }
            }
        }
    }
}

/// Pegangan independen untuk merekam pratinjau OUT 2 (Mic Virtual) di latar
/// tanpa pernah menahan kunci `Mutex<RizukaEngine>`.
#[derive(Clone)]
pub struct Out2PreviewTap {
    tap_add_tx: Arc<Mutex<Option<rtrb::Producer<rtrb::Producer<StereoFrame>>>>>,
    stop_flag: Arc<AtomicBool>,
}

impl Out2PreviewTap {
    pub fn record(&self, duration: Duration) -> Vec<StereoFrame> {
        let target_frames =
            ((TARGET_SAMPLE_RATE as f64 * duration.as_secs_f64()).round() as usize).max(4800);
        let (tap_prod, mut tap_cons) = rtrb::RingBuffer::<StereoFrame>::new(target_frames + 8192);

        let pushed = if let Ok(mut guard) = self.tap_add_tx.lock()
            && let Some(ref mut add_tx) = *guard
        {
            add_tx.push(tap_prod).is_ok()
        } else {
            false
        };
        if !pushed {
            return Vec::new();
        }

        let mut recorded = Vec::with_capacity(target_frames);
        let deadline = Instant::now() + duration + Duration::from_millis(600);
        while recorded.len() < target_frames && Instant::now() < deadline {
            if self.stop_flag.load(Ordering::Acquire) {
                break;
            }
            let avail = tap_cons.slots();
            if avail > 0
                && let Ok(chunk) = tap_cons.read_chunk(avail.min(target_frames - recorded.len()))
            {
                let (a, b) = chunk.as_slices();
                recorded.extend_from_slice(a);
                recorded.extend_from_slice(b);
                chunk.commit_all();
            } else {
                thread::sleep(Duration::from_millis(10));
            }
        }
        recorded
    }
}

/// Mesin audio 4-slot lengkap Rizuka:
/// IN 1 (Mic), IN 2 (Aplikasi), Soundboard, OUT 1 (Monitor), OUT 2 (Mic Virtual).
pub struct RizukaEngine {
    stop_flag: Arc<AtomicBool>,
    params: Arc<MixerParams>,
    telemetry: Arc<EngineTelemetry>,
    config: EngineConfig,
    app_loopback: Option<AppLoopbackHandle>,
    soundboard: Arc<Mutex<SoundboardBank>>,
    tap_add_tx: Arc<Mutex<Option<rtrb::Producer<rtrb::Producer<StereoFrame>>>>>,
    threads: Vec<JoinHandle<()>>,
    logger: Option<EngineLogger>,
}

impl RizukaEngine {
    /// Memulai mesin audio 4-slot baru dengan parameter awal default.
    pub fn start(config: EngineConfig) -> Result<Self, EngineError> {
        Self::start_with_shared(
            config,
            Arc::new(MixerParams::default()),
            Arc::new(Mutex::new(SoundboardBank::default())),
        )
    }

    /// Memulai mesin audio 4-slot menggunakan instance [`MixerParams`] & [`SoundboardBank`] yang sudah ada.
    pub fn start_with_shared(
        config: EngineConfig,
        params: Arc<MixerParams>,
        soundboard: Arc<Mutex<SoundboardBank>>,
    ) -> Result<Self, EngineError> {
        let ring_cap = (TARGET_SAMPLE_RATE as usize / 5).max(8192);
        let (mut mic_tx, mic_rx) = rtrb::RingBuffer::<StereoFrame>::new(ring_cap);
        let (app_tx, app_rx) = rtrb::RingBuffer::<StereoFrame>::new(ring_cap);
        let (out1_tx, mut out1_rx) = rtrb::RingBuffer::<StereoFrame>::new(ring_cap);
        let (out2_tx, mut out2_rx) = rtrb::RingBuffer::<StereoFrame>::new(ring_cap);

        let (sb_ctrl, sb_player) = create_soundboard_pair(TARGET_SAMPLE_RATE);
        if let Ok(mut bank) = soundboard.lock() {
            bank.attach_controller(sb_ctrl);
        }

        let (mut mic_log_tx, mic_log_rx) = rtrb::RingBuffer::<AudioLogEvent>::new(128);
        let (app_log_tx, app_log_rx) = rtrb::RingBuffer::<AudioLogEvent>::new(128);
        let (mut mix_log_tx, mix_log_rx) = rtrb::RingBuffer::<AudioLogEvent>::new(128);
        let (mut out1_log_tx, out1_log_rx) = rtrb::RingBuffer::<AudioLogEvent>::new(128);
        let (mut out2_log_tx, out2_log_rx) = rtrb::RingBuffer::<AudioLogEvent>::new(128);

        let logger = EngineLogger::start(vec![
            mic_log_rx,
            app_log_rx,
            mix_log_rx,
            out1_log_rx,
            out2_log_rx,
        ]);
        logger.info(format!(
            "Memulai RizukaEngine (mode buffer: {}, monitor: {}, mic virtual: {})",
            config.buffer_mode.display_name(),
            config.monitor_label,
            config.virtual_label
        ));

        let stop_flag = Arc::new(AtomicBool::new(false));
        let telemetry = Arc::new(EngineTelemetry::default());
        telemetry.set_buffer_mode(config.buffer_mode);

        let mic_actual_rate = Arc::new(AtomicU32::new(TARGET_SAMPLE_RATE));
        let mic_actual_period = Arc::new(AtomicU32::new(
            ((TARGET_SAMPLE_RATE as u64 * config.buffer_mode.wasapi_buffer_ms() as u64) / 1000)
                .max(144) as u32,
        ));
        let mic_epoch = Arc::new(AtomicU64::new(0));

        // 1. Thread Capture Mic (IN 1)
        let mic_ctx = CaptureLoopContext {
            role: AudioRole::MicIn1,
            device_id: config.mic_device_id.clone(),
            buffer_mode: config.buffer_mode,
            stop_flag: Arc::clone(&stop_flag),
            telemetry: Arc::clone(&telemetry),
            actual_sample_rate: Arc::clone(&mic_actual_rate),
            actual_period_frames: Arc::clone(&mic_actual_period),
            stream_epoch: Arc::clone(&mic_epoch),
        };
        let in1_thread = thread::Builder::new()
            .name("rizuka-in1-mic".to_string())
            .spawn(move || {
                run_capture_loop(mic_ctx, &mut mic_tx, &mut mic_log_tx);
            })?;

        // 2. Pengelola Capture Aplikasi (IN 2 - Windows Process Loopback)
        let app_loopback = AppLoopbackHandle::start(
            config.selected_app_exes.clone(),
            config.buffer_mode,
            Arc::clone(&params),
            Arc::clone(&telemetry),
            app_tx,
            app_log_tx,
        )?;
        if !app_loopback.is_supported() {
            logger.info(
                "IN 2 dinonaktifkan: Windows di bawah versi 2004 (build < 19041). Slot lain tetap aktif.",
            );
        }

        // 3. Thread Render Monitor (OUT 1)
        let mut monitor_sink = WasapiOutputSink::new(
            config.monitor_device_id.clone(),
            config.monitor_label.clone(),
            AudioRole::MonitorOut1,
        );
        let out1_stop = Arc::clone(&stop_flag);
        let out1_tel = Arc::clone(&telemetry);
        let out1_mode = config.buffer_mode;
        let out1_thread = thread::Builder::new()
            .name("rizuka-out1-mon".to_string())
            .spawn(move || {
                let ctx = OutputLoopContext {
                    stop_flag: &out1_stop,
                    connected: &out1_tel.monitor_connected,
                    needs_audio: &out1_tel.monitor_needs_audio,
                    underrun_count: &out1_tel.underrun_count,
                    overrun_count: &out1_tel.overrun_count,
                    log_tx: &mut out1_log_tx,
                    buffer_mode: out1_mode,
                };
                let _ = monitor_sink.run(&mut out1_rx, ctx);
            })?;

        // 4. Thread Render Mic Virtual (OUT 2 via trait VirtualOutputSink)
        let mut virtual_sink: Box<dyn VirtualOutputSink> = if config.virtual_device_id.is_some() {
            Box::new(WasapiOutputSink::new(
                config.virtual_device_id.clone(),
                config.virtual_label.clone(),
                AudioRole::VirtualOut2,
            ))
        } else {
            Box::new(PacedNullOutputSink::new(config.virtual_label.clone()))
        };
        let out2_stop = Arc::clone(&stop_flag);
        let out2_tel = Arc::clone(&telemetry);
        let out2_mode = config.buffer_mode;
        let out2_thread = thread::Builder::new()
            .name("rizuka-out2-virt".to_string())
            .spawn(move || {
                let ctx = OutputLoopContext {
                    stop_flag: &out2_stop,
                    connected: &out2_tel.virtual_connected,
                    needs_audio: &out2_tel.virtual_needs_audio,
                    underrun_count: &out2_tel.underrun_count,
                    overrun_count: &out2_tel.overrun_count,
                    log_tx: &mut out2_log_tx,
                    buffer_mode: out2_mode,
                };
                let _ = virtual_sink.run(&mut out2_rx, ctx);
            })?;

        let (tap_add_tx, tap_add_rx) = rtrb::RingBuffer::<rtrb::Producer<StereoFrame>>::new(4);
        let tap_add_tx = Arc::new(Mutex::new(Some(tap_add_tx)));

        // 5. Thread Mixer Master (IN 1 + IN 2 + Soundboard -> OUT 1 & OUT 2)
        let mix_stop = Arc::clone(&stop_flag);
        let mix_params = Arc::clone(&params);
        let mix_tel = Arc::clone(&telemetry);
        let mix_mode = config.buffer_mode;
        let mix_thread = thread::Builder::new()
            .name("rizuka-mixer".to_string())
            .spawn(move || {
                mixer_thread_loop(
                    mix_mode,
                    mix_stop,
                    mix_params,
                    mix_tel,
                    mic_rx,
                    mic_actual_rate,
                    mic_actual_period,
                    mic_epoch,
                    app_rx,
                    sb_player,
                    out1_tx,
                    out2_tx,
                    tap_add_rx,
                    &mut mix_log_tx,
                );
            })?;

        Ok(Self {
            stop_flag,
            params,
            telemetry,
            config,
            app_loopback: Some(app_loopback),
            soundboard,
            tap_add_tx,
            threads: vec![in1_thread, out1_thread, out2_thread, mix_thread],
            logger: Some(logger),
        })
    }

    pub fn params(&self) -> &Arc<MixerParams> {
        &self.params
    }

    pub fn telemetry(&self) -> &Arc<EngineTelemetry> {
        &self.telemetry
    }

    pub fn config(&self) -> &EngineConfig {
        &self.config
    }

    pub fn is_app_loopback_supported(&self) -> bool {
        self.app_loopback
            .as_ref()
            .is_some_and(AppLoopbackHandle::is_supported)
    }

    /// Memperbarui daftar aplikasi (`.exe`) yang ditangkap ke IN 2 secara langsung.
    pub fn set_selected_apps(&mut self, exes: Vec<String>) {
        self.config.selected_app_exes = exes.clone();
        if let Some(ref handle) = self.app_loopback {
            handle.set_selected_exes(exes);
        }
    }

    /// Mendekode berkas audio sekali di luar thread audio lalu memuatnya ke pad soundboard.
    pub fn load_sound_file(
        &self,
        slot_id: u32,
        path: &Path,
        gain: f32,
        mode: SoundPlayMode,
    ) -> Result<f32, SoundboardError> {
        let decoded = decode_audio_file(path, TARGET_SAMPLE_RATE)?;
        let duration_secs = decoded.len() as f32 / TARGET_SAMPLE_RATE as f32;
        self.load_sound_pcm(slot_id, decoded, gain, mode);
        Ok(duration_secs)
    }

    /// Mendekode byte audio di memori sekali lalu memuatnya ke pad soundboard.
    pub fn load_sound_bytes(
        &self,
        slot_id: u32,
        bytes: &[u8],
        ext_hint: Option<&str>,
        gain: f32,
        mode: SoundPlayMode,
    ) -> Result<f32, SoundboardError> {
        let decoded = decode_audio_bytes(bytes, ext_hint, TARGET_SAMPLE_RATE)?;
        let duration_secs = decoded.len() as f32 / TARGET_SAMPLE_RATE as f32;
        self.load_sound_pcm(slot_id, decoded, gain, mode);
        Ok(duration_secs)
    }

    /// Memasang klip PCM `i16` stereo 48 kHz yang sudah didekode ke slot soundboard.
    pub fn load_sound_pcm(
        &self,
        slot_id: u32,
        samples: SoundClip,
        gain: f32,
        mode: SoundPlayMode,
    ) {
        self.soundboard_trigger()
            .load_pcm(slot_id, samples, gain, mode);
    }

    pub fn update_sound_pad(&self, slot_id: u32, gain: f32, mode: SoundPlayMode) {
        self.soundboard_trigger().update_pad(slot_id, gain, mode);
    }

    pub fn trigger_sound_pad(&self, slot_id: u32) {
        self.soundboard_trigger().trigger_pad(slot_id);
    }

    pub fn stop_sound_pad(&self, slot_id: u32) {
        if let Ok(mut bank) = self.soundboard.lock()
            && let Some(ref mut ctrl) = bank.controller
        {
            ctrl.stop_slot(slot_id);
        }
    }

    pub fn stop_all_sounds(&self) {
        self.soundboard_trigger().stop_all();
    }

    pub fn remove_sound_pad(&self, slot_id: u32) {
        self.soundboard_trigger().remove_pad(slot_id);
    }

    pub fn is_sound_pad_playing(&self, slot_id: u32) -> bool {
        if let Ok(bank) = self.soundboard.lock()
            && let Some(ref ctrl) = bank.controller
        {
            return ctrl.is_slot_playing(slot_id);
        }
        false
    }

    pub fn any_sound_playing(&self) -> bool {
        if let Ok(bank) = self.soundboard.lock()
            && let Some(ref ctrl) = bank.controller
        {
            return ctrl.any_playing();
        }
        false
    }

    pub fn collect_soundboard_garbage(&self) {
        self.soundboard_trigger().collect_garbage();
    }

    /// Mengembalikan pegangan aman untuk memicu/menghentikan/memuat soundboard dari thread lain.
    pub fn soundboard_trigger(&self) -> SoundboardTrigger {
        SoundboardTrigger {
            bank: Arc::clone(&self.soundboard),
        }
    }

    /// Mengembalikan pegangan atomic bebas-kunci untuk mengecek pad soundboard yang aktif di UI.
    pub fn soundboard_play_state(&self) -> Option<SoundboardPlayState> {
        self.soundboard
            .lock()
            .ok()
            .and_then(|b| b.controller.as_ref().map(SoundboardController::play_state))
    }

    /// Mengembalikan pegangan perekam pratinjau OUT 2 yang tidak menahan mutex engine.
    pub fn preview_tap(&self) -> Out2PreviewTap {
        Out2PreviewTap {
            tap_add_tx: Arc::clone(&self.tap_add_tx),
            stop_flag: Arc::clone(&self.stop_flag),
        }
    }

    /// Merekam sampel yang dikirim ke OUT 2 (Mic Virtual) selama `duration` (untuk tes pratinjau).
    pub fn record_out2_preview(&self, duration: Duration) -> Vec<StereoFrame> {
        self.preview_tap().record(duration)
    }

    pub fn log_path(&self) -> Option<&std::path::PathBuf> {
        self.logger.as_ref().map(|l| l.log_path())
    }

    /// Menghentikan mesin saat ini lalu memulai ulang dengan `new_config`,
    /// sambil mempertahankan semua posisi slider, mute, toggle, dan soundboard.
    pub fn restart_with(&mut self, new_config: EngineConfig) -> Result<(), EngineError> {
        let shared_params = Arc::clone(&self.params);
        let shared_sb = Arc::clone(&self.soundboard);
        self.stop();
        *self = Self::start_with_shared(new_config, shared_params, shared_sb)?;
        Ok(())
    }

    /// Menghentikan seluruh stream secara bersih dan menunggu semua thread selesai.
    /// Idempoten: pemanggilan ulang (misal dari `Drop` setelah `restart_with`) tidak boleh
    /// memutus `SoundboardController` milik instance mesin baru yang berbagi `SoundboardBank`.
    pub fn stop(&mut self) {
        if self.stop_flag.swap(true, Ordering::AcqRel) {
            return;
        }
        if let Some(mut app) = self.app_loopback.take() {
            app.stop();
        }
        for h in self.threads.drain(..) {
            let _ = h.join();
        }
        if let Ok(mut bank) = self.soundboard.lock() {
            bank.detach_controller();
        }
        if let Some(logger) = self.logger.take() {
            logger.info("RizukaEngine dihentikan.");
            drop(logger);
        }
    }
}

impl Drop for RizukaEngine {
    fn drop(&mut self) {
        self.stop();
    }
}

#[allow(clippy::too_many_arguments)]
fn mixer_thread_loop(
    buffer_mode: BufferMode,
    stop_flag: Arc<AtomicBool>,
    params: Arc<MixerParams>,
    telemetry: Arc<EngineTelemetry>,
    mut mic_rx: rtrb::Consumer<StereoFrame>,
    mic_actual_rate: Arc<AtomicU32>,
    mic_actual_period: Arc<AtomicU32>,
    mic_epoch: Arc<AtomicU64>,
    mut app_rx: rtrb::Consumer<StereoFrame>,
    mut sb_player: SoundboardPlayer,
    mut out1_tx: rtrb::Producer<StereoFrame>,
    mut out2_tx: rtrb::Producer<StereoFrame>,
    mut tap_add_rx: rtrb::Consumer<rtrb::Producer<StereoFrame>>,
    log_tx: &mut AudioLogProducer,
) {
    let _mmcss = match MmcssGuard::enter_pro_audio() {
        Ok(guard) => Some(guard),
        Err(code) => {
            push_audio_event(
                log_tx,
                AudioLogEvent::MmcssFailed {
                    role: AudioRole::MonitorOut1,
                    code,
                },
            );
            None
        }
    };

    let tick_ms = buffer_mode.mixer_tick_ms();
    let block_frames = ((TARGET_SAMPLE_RATE as usize * tick_ms as usize) / 1000).max(128);
    let target_fill_frames =
        ((TARGET_SAMPLE_RATE as usize * buffer_mode.capture_ring_target_ms() as usize) / 1000)
            .max(block_frames);

    let mut seen_mic_epoch = mic_epoch.load(Ordering::Acquire);
    let init_mic_rate = mic_actual_rate.load(Ordering::Acquire).max(8_000);
    let init_mic_period = mic_actual_period.load(Ordering::Acquire);
    let init_mic_target = buffer_mode.adaptive_ring_frames(true, init_mic_period, init_mic_rate);
    let mut mic_resampler = AdaptiveRingResampler::new(
        init_mic_rate,
        TARGET_SAMPLE_RATE,
        block_frames * 2,
        init_mic_target,
    );
    let mut app_resampler = AdaptiveRingResampler::new(
        TARGET_SAMPLE_RATE,
        TARGET_SAMPLE_RATE,
        block_frames * 2,
        target_fill_frames,
    );

    let mut mic_buf = vec![StereoFrame::default(); block_frames];
    let mut mic_dsp_buf = vec![[0.0f32; 2]; block_frames];
    let mut mic_dsp = MicDspChain::new(TARGET_SAMPLE_RATE, block_frames);
    let mut app_buf = vec![StereoFrame::default(); block_frames];
    let mut sb_raw_buf = vec![[0.0f32; 2]; block_frames];
    let mut sb_buf = vec![StereoFrame::default(); block_frames];
    let mut out1_buf = vec![StereoFrame::default(); block_frames];
    let mut out2_buf = vec![StereoFrame::default(); block_frames];
    let mut mixer = MixerProcessor::new(&params);
    let mut active_tap: Option<rtrb::Producer<StereoFrame>> = None;

    let timer = HighResPeriodicTimer::new(tick_ms);
    let start_instant = Instant::now();
    let mut produced_frames: u64 = 0;
    let mut mic_was_active = false;
    let mut mic_had_audio_once = false;
    let mut mic_dsp_was_active = false;
    let mut app_was_active = false;

    while !stop_flag.load(Ordering::Acquire) {
        if let Some(ref t) = timer {
            t.wait(50);
        } else {
            thread::sleep(Duration::from_millis(tick_ms as u64));
        }
        if stop_flag.load(Ordering::Acquire) {
            break;
        }

        while let Ok(new_tap) = tap_add_rx.pop() {
            active_tap = Some(new_tap);
        }

        let elapsed_secs = start_instant.elapsed().as_secs_f64();
        let expected_total = (elapsed_secs * TARGET_SAMPLE_RATE as f64) as u64;
        let mut due_frames = expected_total.saturating_sub(produced_frames) as usize;

        if due_frames > block_frames * 4 {
            produced_frames = expected_total.saturating_sub(block_frames as u64);
            due_frames = block_frames;
        }

        while due_frames >= 64 {
            let chunk = due_frames.min(block_frames);

            let current_epoch = mic_epoch.load(Ordering::Acquire);
            if current_epoch != seen_mic_epoch {
                seen_mic_epoch = current_epoch;
                let new_rate = mic_actual_rate.load(Ordering::Acquire).max(8_000);
                let new_period = mic_actual_period.load(Ordering::Acquire);
                let new_target = buffer_mode.adaptive_ring_frames(true, new_period, new_rate);
                mic_resampler = AdaptiveRingResampler::new(
                    new_rate,
                    TARGET_SAMPLE_RATE,
                    block_frames * 2,
                    new_target,
                );
                mic_had_audio_once = false;
            }

            let mic_wanted = telemetry.mic_connected.load(Ordering::Relaxed)
                && !params.mic_muted.load(Ordering::Relaxed);
            let mic_slice = if mic_wanted {
                mic_was_active = true;
                match mic_resampler.pull_frames(&mut mic_rx, &mut mic_buf[..chunk]) {
                    PullStatus::Ok => {
                        mic_had_audio_once = true;
                    }
                    PullStatus::Priming => {}
                    PullStatus::Underrun(missing) => {
                        if mic_had_audio_once {
                            telemetry
                                .underrun_count
                                .fetch_add(missing as u64, Ordering::Relaxed);
                            push_audio_event(
                                log_tx,
                                AudioLogEvent::Underrun {
                                    role: AudioRole::MicIn1,
                                    missing_frames: missing as u32,
                                },
                            );
                        }
                    }
                    PullStatus::OverrunDropped(dropped) => {
                        telemetry
                            .overrun_count
                            .fetch_add(dropped as u64, Ordering::Relaxed);
                        push_audio_event(
                            log_tx,
                            AudioLogEvent::Overrun {
                                role: AudioRole::MicIn1,
                                dropped_frames: dropped as u32,
                            },
                        );
                    }
                }

                // Jalankan pembersih suara 4 mode (None/Low/Mid/High) & Voice Changer pada Mic (IN 1).
                let noise_mode = params.noise_cancel_mode();
                let preset = params.voice_preset();
                if noise_mode != NoiseCancelMode::None || preset != VoicePreset::Normal {
                    mic_dsp_was_active = true;
                    for (dst, &src) in mic_dsp_buf[..chunk].iter_mut().zip(&mic_buf[..chunk]) {
                        *dst = [src.l, src.r];
                    }
                    mic_dsp.process_block(noise_mode, preset, &mut mic_dsp_buf[..chunk]);
                    for (dst, &[l, r]) in mic_buf[..chunk].iter_mut().zip(&mic_dsp_buf[..chunk]) {
                        *dst = StereoFrame { l, r };
                    }
                } else if mic_dsp_was_active {
                    mic_dsp.reset();
                    mic_dsp_was_active = false;
                }

                Some(&mic_buf[..chunk])
            } else {
                if mic_was_active {
                    mic_resampler.reset();
                    mic_dsp.reset();
                    mic_dsp_was_active = false;
                    mic_was_active = false;
                    mic_had_audio_once = false;
                }
                drain_ring(&mut mic_rx);
                None
            };

            let app_wanted = telemetry.app_connected.load(Ordering::Relaxed)
                && !params.app_muted.load(Ordering::Relaxed);
            let app_slice = if app_wanted {
                app_was_active = true;
                let _ = app_resampler.pull_frames(&mut app_rx, &mut app_buf[..chunk]);
                Some(&app_buf[..chunk])
            } else {
                if app_was_active {
                    app_resampler.reset();
                    app_was_active = false;
                }
                drain_ring(&mut app_rx);
                None
            };

            let sb_slice = if sb_player.render_block(&mut sb_raw_buf[..chunk]) {
                for (dst, &[l, r]) in sb_buf[..chunk].iter_mut().zip(&sb_raw_buf[..chunk]) {
                    *dst = StereoFrame { l, r };
                }
                Some(&sb_buf[..chunk])
            } else {
                None
            };

            let route = mixer.process_block(
                &params,
                &telemetry,
                mic_slice,
                app_slice,
                sb_slice,
                &mut out1_buf[..chunk],
                &mut out2_buf[..chunk],
            );

            if route.out1_active {
                push_frames(&mut out1_tx, &out1_buf[..chunk]);
            }
            if route.out2_active {
                push_frames(&mut out2_tx, &out2_buf[..chunk]);
            }
            if let Some(ref mut tap) = active_tap {
                if tap.is_abandoned() {
                    active_tap = None;
                } else {
                    push_frames(tap, &out2_buf[..chunk]);
                }
            }

            produced_frames += chunk as u64;
            due_frames -= chunk;
            telemetry.ticks_processed.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[inline]
fn drain_ring(consumer: &mut rtrb::Consumer<StereoFrame>) {
    let avail = consumer.slots();
    if avail > 0
        && let Ok(chunk) = consumer.read_chunk(avail)
    {
        chunk.commit_all();
    }
}

#[inline]
fn push_frames(producer: &mut rtrb::Producer<StereoFrame>, src: &[StereoFrame]) {
    let writable = producer.slots().min(src.len());
    if writable > 0
        && let Ok(mut chunk) = producer.write_chunk(writable)
    {
        let (first, second) = chunk.as_mut_slices();
        let first_len = first.len();
        first.copy_from_slice(&src[..first_len]);
        if !second.is_empty() {
            second.copy_from_slice(&src[first_len..writable]);
        }
        chunk.commit_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_with_preserves_soundboard_playback_across_buffer_mode_switches() {
        let mut engine = RizukaEngine::start(EngineConfig::default()).unwrap();
        let trigger = engine.soundboard_trigger();
        let s = rizuka_soundboard::f32_to_i16(0.25);
        let clip: SoundClip = Arc::from(vec![[s, s]; TARGET_SAMPLE_RATE as usize].into_boxed_slice());
        engine.load_sound_pcm(0, clip, 0.8, SoundPlayMode::Loop);

        for mode in [
            BufferMode::LowLatency,
            BufferMode::PotatoSafe,
            BufferMode::Balanced,
        ] {
            let mut cfg = engine.config().clone();
            cfg.buffer_mode = mode;
            engine.restart_with(cfg).unwrap();
        }

        // Uji pemicuan lewat SoundboardTrigger (jalur hotkey & UI) setelah ganti mode buffer.
        trigger.trigger_pad(0);
        let deadline = Instant::now() + Duration::from_millis(600);
        let mut playing = false;
        while Instant::now() < deadline {
            if engine.is_sound_pad_playing(0) {
                playing = true;
                break;
            }
            thread::sleep(Duration::from_millis(15));
        }
        assert!(
            playing,
            "Soundboard harus tetap bisa diputar setelah restart_with (ganti mode buffer)"
        );

        engine.stop_all_sounds();
        engine.stop();
    }

    #[test]
    fn deferred_soundboard_pad_loads_on_demand_and_evicts_when_idle() {
        let tmp_dir = std::env::temp_dir().join("rizuka_test_deferred_sb");
        let _ = rizuka_soundboard::ensure_builtin_wav_assets(&tmp_dir);
        let wav_path = tmp_dir.join("bruh.wav");

        let mut engine = RizukaEngine::start(EngineConfig::default()).unwrap();
        let trigger = engine.soundboard_trigger();
        trigger.register_deferred_file(7, wav_path, 0.8, SoundPlayMode::Loop);
        assert!(
            !trigger.is_slot_loaded(7),
            "pad deferred tidak boleh langsung memuat PCM ke RAM saat pendaftaran"
        );

        trigger.trigger_pad(7);
        let deadline = Instant::now() + Duration::from_millis(1200);
        while Instant::now() < deadline && !engine.is_sound_pad_playing(7) {
            thread::sleep(Duration::from_millis(15));
        }
        assert!(
            trigger.is_slot_loaded(7) && engine.is_sound_pad_playing(7),
            "pad deferred harus otomatis dimuat dan diputar saat ditekan"
        );

        // Stop lalu simulasikan batas waktu idle terlewati -> harus langsung dibebaskan dari RAM.
        trigger.stop_all();
        let stop_deadline = Instant::now() + Duration::from_millis(400);
        while Instant::now() < stop_deadline && engine.is_sound_pad_playing(7) {
            thread::sleep(Duration::from_millis(10));
        }
        if let Ok(mut bank) = engine.soundboard.lock()
            && let Some(meta) = bank.deferred.get_mut(&7)
        {
            meta.last_active = Instant::now() - DEFERRED_IDLE_EVICT - Duration::from_secs(1);
        }
        trigger.collect_garbage();
        assert!(
            !trigger.is_slot_loaded(7),
            "pad deferred yang diam melebihi batas waktu harus dilepas dari RAM"
        );

        engine.stop();
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
