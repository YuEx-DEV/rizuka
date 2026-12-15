use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{self, CornerRadius, Margin, Stroke, Vec2};
use global_hotkey::HotKeyState;
use rizuka_engine::{
    EngineTelemetry, MIC_MAX_VOLUME_PCT, MixerParams, NoiseCancelMode, Out2PreviewTap,
    RizukaEngine, SoundClip, SoundboardPlayState, SoundboardTrigger, TARGET_SAMPLE_RATE,
    VoicePreset, perceptual_pct_to_gain, play_stereo_preview_once,
};
use rizuka_soundboard::{MAX_SOUNDBOARD_SLOTS, SoundPlayMode, decode_audio_file};

use crate::config::{
    AppConfig, MicHotkeyMode, NoiseCancelSetting, PadConfig, PadModeSetting, ThemePreference,
    is_windows_startup_enabled, set_windows_startup_enabled,
};
use crate::hotkey::{GlobalHotkeyService, HotkeyAction};
use crate::modals::{
    EditPadOutcome, EditingPadState, render_app_picker_modal, render_edit_pad_modal,
    render_modal_backdrop,
};
use crate::settings::{SettingsOutput, SettingsState, render_settings};
use crate::shared::{
    DeviceInventory, EAGER_MAX_DECODED_BYTES, build_engine_config, build_hotkey_bindings,
    is_supported_audio_ext, resolve_sounds_dir, sync_pads_via_trigger,
};
use crate::theme::{
    Palette, apply_theme, draw_divider, flat_action_button, flat_link, flat_slider,
    flat_slider_range, flat_sound_pad, install_fonts, status_pill, studio_voice_button,
    vu_meter_bar,
};
use crate::tray::{TrayCommand, TrayService};
use crate::wizard::{WizardOutput, WizardState, render_wizard};

#[derive(Copy, Clone, Eq, PartialEq)]
enum ScreenMode {
    Wizard,
    Mixer,
    Settings,
}

enum BgEvent {
    StartupReady {
        inv: DeviceInventory,
        engine: Option<Arc<Mutex<RizukaEngine>>>,
        params: Option<Arc<MixerParams>>,
        telemetry: Option<Arc<EngineTelemetry>>,
        sb_trigger: Option<SoundboardTrigger>,
        sb_play_state: Option<SoundboardPlayState>,
        preview_tap: Option<Out2PreviewTap>,
        engine_error: Option<String>,
        hk_service: Option<GlobalHotkeyService>,
    },
    HotkeyFired(HotkeyAction),
    SoundDecoded {
        path: PathBuf,
        result: Result<SoundClip, String>,
    },
    PreviewFinished(Result<(), String>),
}

#[derive(Default)]
struct SmoothedMeters {
    mic: f32,
    app: f32,
    mon: f32,
    virt: f32,
}

impl SmoothedMeters {
    fn update(&mut self, target_mic: f32, target_app: f32, target_mon: f32, target_virt: f32) {
        self.mic = self.mic * 0.55 + target_mic * 0.45;
        self.app = self.app * 0.55 + target_app * 0.45;
        self.mon = self.mon * 0.55 + target_mon * 0.45;
        self.virt = self.virt * 0.55 + target_virt * 0.45;
    }
}

pub struct RizukaApp {
    config: AppConfig,
    inv: DeviceInventory,
    sounds_dir: PathBuf,
    engine: Option<Arc<Mutex<RizukaEngine>>>,
    params: Option<Arc<MixerParams>>,
    telemetry: Option<Arc<EngineTelemetry>>,
    sb_trigger: Option<SoundboardTrigger>,
    sb_play_state: Option<SoundboardPlayState>,
    preview_tap: Option<Out2PreviewTap>,
    engine_error: Option<String>,
    hk_service: Option<GlobalHotkeyService>,
    tray: Option<TrayService>,

    // State PTT/PTM bersama untuk callback thread hotkey (nol lag walau UI tersembunyi).
    ptt_held: Arc<AtomicBool>,
    mic_manual_muted: Arc<AtomicBool>,
    mic_mode_code: Arc<AtomicU8>,
    bg_rx: mpsc::Receiver<BgEvent>,
    bg_tx: mpsc::Sender<BgEvent>,

    screen: ScreenMode,
    wizard_state: WizardState,
    settings_state: SettingsState,

    show_app_picker: bool,
    editing_pad: Option<EditingPadState>,
    sb_delete_mode: bool,
    sb_search: String,
    sb_filtered_cache: Vec<usize>,
    last_sb_gc: Instant,
    pad_flash_until: HashMap<u32, Instant>,
    meters: SmoothedMeters,

    toast_text: String,
    toast_until: Option<Instant>,
    dirty_since: Option<Instant>,

    last_applied_dark: Option<bool>,
    hidden_to_tray: bool,
    really_quit: bool,
    boot_pending: bool,

    telemetry_watch: Arc<Mutex<Option<Arc<EngineTelemetry>>>>,
    watch_mixer_visible: Arc<AtomicBool>,
    watch_stop: Arc<AtomicBool>,
}

const METER_NOISE_FLOOR: f32 = 0.005;

/// Menskalakan puncak audio linear (`0.0..=1.0`) ke skala visual meter dengan batas noise floor
/// sekitar `-46 dBFS` agar desis halus mic saat diam tidak memicu repaint 20 FPS terus-menerus.
fn scale_meter_level(peak: f32) -> f32 {
    if !peak.is_finite() || peak <= METER_NOISE_FLOOR {
        return 0.0;
    }
    ((peak.min(1.0) - METER_NOISE_FLOOR) / (1.0 - METER_NOISE_FLOOR)).powf(0.55)
}

#[inline]
fn peak_to_led(peak: f32) -> u8 {
    (scale_meter_level(peak) * 18.0).round() as u8
}

#[inline]
fn should_repaint_meter(leds: [u8; 4], last_leds: &mut [u8; 4], decay_left: &mut u8) -> bool {
    if leds != *last_leds {
        *last_leds = leds;
        *decay_left = 6;
        true
    } else if *decay_left > 0 {
        *decay_left -= 1;
        true
    } else {
        false
    }
}

impl RizukaApp {
    pub fn new(cc: &eframe::CreationContext<'_>, start_minimized: bool) -> Self {
        install_fonts(&cc.egui_ctx);

        let config = AppConfig::load_or_default();
        let inv = DeviceInventory::default();
        let sounds_dir = resolve_sounds_dir();

        let ptt_held = Arc::new(AtomicBool::new(false));
        let mic_manual_muted = Arc::new(AtomicBool::new(config.mic_muted));
        let mic_mode_code = Arc::new(AtomicU8::new(config.mic_hotkey_mode.as_u8()));
        let (bg_tx, bg_rx) = mpsc::channel::<BgEvent>();

        // Scan perangkat, mesin audio WASAPI, decode pad bawaan, dan hotkey dijalankan di latar
        // agar jendela aplikasi tampil dalam < 1 detik tanpa menunggu inisialisasi audio.
        {
            let cfg_boot = config.clone();
            let sounds_boot = sounds_dir.clone();
            let tx_boot = bg_tx.clone();
            let ctx_boot = cc.egui_ctx.clone();
            let ptt_ref = Arc::clone(&ptt_held);
            let manual_ref = Arc::clone(&mic_manual_muted);
            let mode_ref = Arc::clone(&mic_mode_code);

            let _ = thread::Builder::new()
                .name("rizuka-boot".to_string())
                .spawn(move || {
                    let boot_inv = DeviceInventory::scan();
                    let engine_cfg = build_engine_config(&cfg_boot, &boot_inv);
                    let (
                        engine,
                        params,
                        telemetry,
                        sb_trigger,
                        sb_play_state,
                        preview_tap,
                        engine_error,
                    ) = match RizukaEngine::start(engine_cfg) {
                        Ok(eng) => {
                            let params = Arc::clone(eng.params());
                            let telemetry = Arc::clone(eng.telemetry());
                            let sb_trigger = eng.soundboard_trigger();
                            let sb_play_state = eng.soundboard_play_state();
                            let preview_tap = eng.preview_tap();
                            cfg_boot.apply_to_params(&params, false);
                            (
                                Some(Arc::new(Mutex::new(eng))),
                                Some(params),
                                Some(telemetry),
                                Some(sb_trigger),
                                sb_play_state,
                                Some(preview_tap),
                                None,
                            )
                        }
                        Err(e) => (
                            None,
                            None,
                            None,
                            None,
                            None,
                            None,
                            Some(format!(
                                "{}: {e}",
                                cfg_boot.language.t(
                                    "Failed to start audio engine",
                                    "Gagal menyalakan mesin audio"
                                )
                            )),
                        ),
                    };

                    let hk_service = match (sb_trigger.as_ref(), params.as_ref()) {
                        (Some(trig_ref), Some(params_ref)) => {
                            let trig = trig_ref.clone();
                            let params_for_hk = Arc::clone(params_ref);
                            let bindings = build_hotkey_bindings(
                                &cfg_boot.pads,
                                &cfg_boot.stop_all_hotkey,
                                cfg_boot.mic_hotkey_mode,
                                &cfg_boot.mic_hotkey,
                            );

                            let tx_hk = tx_boot.clone();
                            let ctx_hk = ctx_boot.clone();

                            GlobalHotkeyService::start(bindings, move |action, state| match action {
                                HotkeyAction::TriggerPad(slot_id)
                                    if state == HotKeyState::Pressed =>
                                {
                                    trig.trigger_pad(slot_id);
                                    let _ = tx_hk.send(BgEvent::HotkeyFired(action));
                                    ctx_hk.request_repaint();
                                }
                                HotkeyAction::StopAllSounds if state == HotKeyState::Pressed => {
                                    trig.stop_all();
                                    let _ = tx_hk.send(BgEvent::HotkeyFired(action));
                                    ctx_hk.request_repaint();
                                }
                                HotkeyAction::MicHoldKey => {
                                    let is_down = state == HotKeyState::Pressed;
                                    ptt_ref.store(is_down, Ordering::Relaxed);
                                    let mode =
                                        MicHotkeyMode::from_u8(mode_ref.load(Ordering::Relaxed));
                                    let manual = manual_ref.load(Ordering::Relaxed);
                                    let eff_mute = match mode {
                                        MicHotkeyMode::Normal => manual,
                                        MicHotkeyMode::PushToTalk => manual || !is_down,
                                        MicHotkeyMode::PushToMute => manual || is_down,
                                    };
                                    params_for_hk.mic_muted.store(eff_mute, Ordering::Relaxed);
                                    ctx_hk.request_repaint();
                                }
                                _ => {}
                            })
                            .ok()
                            .map(|(svc, _warns)| svc)
                        }
                        _ => None,
                    };

                    // Kirim StartupReady SEGERA sebelum decode file soundboard agar UI & audio
                    // langsung siap dalam sekejap; pad soundboard dimuat asinkron setelahnya.
                    let sb_preload = sb_trigger.clone();
                    let _ = tx_boot.send(BgEvent::StartupReady {
                        inv: boot_inv,
                        engine,
                        params,
                        telemetry,
                        sb_trigger,
                        sb_play_state,
                        preview_tap,
                        engine_error,
                        hk_service,
                    });
                    ctx_boot.request_repaint();

                    if let Some(trig) = sb_preload {
                        sync_pads_via_trigger(&trig, &cfg_boot.pads, &sounds_boot);
                        ctx_boot.request_repaint();
                    }
                });
        }

        let tray = TrayService::start(
            cc.egui_ctx.clone(),
            config.mic_muted,
            config.virtual_muted,
            config.language,
        )
        .ok();

        let screen = if config.wizard_completed {
            ScreenMode::Mixer
        } else {
            ScreenMode::Wizard
        };

        let settings_state = SettingsState {
            windows_startup: is_windows_startup_enabled(),
            ..Default::default()
        };

        let telemetry_watch: Arc<Mutex<Option<Arc<EngineTelemetry>>>> = Arc::new(Mutex::new(None));
        let watch_mixer_visible = Arc::new(AtomicBool::new(
            !start_minimized && screen == ScreenMode::Mixer,
        ));
        let watch_stop = Arc::new(AtomicBool::new(false));
        {
            let tel_w = Arc::clone(&telemetry_watch);
            let vis_w = Arc::clone(&watch_mixer_visible);
            let stop_w = Arc::clone(&watch_stop);
            let ctx_w = cc.egui_ctx.clone();
            let _ = thread::Builder::new()
                .name("rizuka-ui-watch".to_string())
                .spawn(move || {
                    let mut decay_left = 0u8;
                    let mut last_leds = [0u8; 4];
                    while !stop_w.load(Ordering::Relaxed) {
                        if vis_w.load(Ordering::Relaxed) {
                            let leds = if let Ok(g) = tel_w.lock()
                                && let Some(ref tel) = *g
                            {
                                [
                                    peak_to_led(tel.in1_mic_peak()),
                                    peak_to_led(tel.in2_app_peak()),
                                    peak_to_led(tel.out1_mon_peak()),
                                    peak_to_led(tel.out2_virt_peak()),
                                ]
                            } else {
                                [0u8; 4]
                            };
                            if should_repaint_meter(leds, &mut last_leds, &mut decay_left) {
                                // Non-zero delay meminta tepat 1 frame di egui (request_repaint()
                                // memicu 2 frame berturut-turut, menggandakan beban OpenGL/CPU).
                                ctx_w.request_repaint_after(Duration::from_millis(1));
                            }
                            thread::sleep(Duration::from_millis(60));
                        } else {
                            decay_left = 0;
                            last_leds = [0u8; 4];
                            thread::sleep(Duration::from_millis(120));
                        }
                    }
                });
        }

        let mut app = Self {
            config,
            inv,
            sounds_dir,
            engine: None,
            params: None,
            telemetry: None,
            sb_trigger: None,
            sb_play_state: None,
            preview_tap: None,
            engine_error: None,
            hk_service: None,
            tray,
            ptt_held,
            mic_manual_muted,
            mic_mode_code,
            bg_rx,
            bg_tx,
            screen,
            wizard_state: WizardState { step: 1 },
            settings_state,
            show_app_picker: false,
            editing_pad: None,
            sb_delete_mode: false,
            sb_search: String::new(),
            sb_filtered_cache: Vec::new(),
            last_sb_gc: Instant::now(),
            pad_flash_until: HashMap::new(),
            meters: SmoothedMeters::default(),
            toast_text: String::new(),
            toast_until: None,
            dirty_since: None,
            last_applied_dark: None,
            hidden_to_tray: start_minimized,
            really_quit: false,
            boot_pending: true,
            telemetry_watch,
            watch_mixer_visible,
            watch_stop,
        };

        app.apply_active_theme(&cc.egui_ctx);
        if start_minimized {
            cc.egui_ctx
                .send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        app
    }

    fn resolve_dark_mode(&self, ctx: &egui::Context) -> bool {
        match self.config.theme {
            ThemePreference::Light => false,
            ThemePreference::Dark => true,
            ThemePreference::System => ctx
                .system_theme()
                .map(|t| t == egui::Theme::Dark)
                .unwrap_or(false),
        }
    }

    fn apply_active_theme(&mut self, ctx: &egui::Context) {
        let dark = self.resolve_dark_mode(ctx);
        if self.last_applied_dark != Some(dark) {
            apply_theme(ctx, Palette::from_dark(dark));
            self.last_applied_dark = Some(dark);
        }
    }

    fn current_palette(&self, ctx: &egui::Context) -> Palette {
        Palette::from_dark(self.resolve_dark_mode(ctx))
    }

    fn show_toast(&mut self, msg: impl Into<String>) {
        self.toast_text = msg.into();
        self.toast_until = Some(Instant::now() + Duration::from_millis(1800));
    }

    fn mark_dirty(&mut self) {
        self.dirty_since = Some(Instant::now());
    }

    fn flush_config_now(&mut self) {
        if let Some(ref params) = self.params {
            self.config.sync_from_params(params);
        }
        let _ = self.config.save();
        self.dirty_since = None;
    }

    fn sync_mic_effective_mute(&self) {
        let held = self.ptt_held.load(Ordering::Relaxed);
        let manual = self.config.mic_muted;
        self.mic_manual_muted.store(manual, Ordering::Relaxed);
        self.mic_mode_code
            .store(self.config.mic_hotkey_mode.as_u8(), Ordering::Relaxed);
        let eff_mute = match self.config.mic_hotkey_mode {
            MicHotkeyMode::Normal => manual,
            MicHotkeyMode::PushToTalk => manual || !held,
            MicHotkeyMode::PushToMute => manual || held,
        };
        if let Some(ref params) = self.params {
            params.mic_muted.store(eff_mute, Ordering::Relaxed);
        }
    }

    fn reload_hotkeys(&self) {
        if let Some(ref svc) = self.hk_service {
            let bindings = build_hotkey_bindings(
                &self.config.pads,
                &self.config.stop_all_hotkey,
                self.config.mic_hotkey_mode,
                &self.config.mic_hotkey,
            );
            svc.update_bindings(bindings);
        }
    }

    fn restart_engine_from_config(&mut self) {
        let l = self.config.language;
        let new_cfg = build_engine_config(&self.config, &self.inv);
        if let Some(ref eng_arc) = self.engine {
            let mut err_msg = None;
            let mut refreshed = None;
            if let Ok(mut guard) = eng_arc.lock() {
                if let Err(e) = guard.restart_with(new_cfg) {
                    err_msg = Some(format!(
                        "{}: {e}",
                        l.t("Failed to restart audio engine", "Gagal memulai ulang mesin")
                    ));
                } else {
                    self.config
                        .apply_to_params(guard.params(), self.ptt_held.load(Ordering::Relaxed));
                    refreshed = Some((
                        Arc::clone(guard.params()),
                        Arc::clone(guard.telemetry()),
                        guard.soundboard_trigger(),
                        guard.soundboard_play_state(),
                        guard.preview_tap(),
                    ));
                }
            }
            if let Some((params, tel, sb_trig, sb_state, tap)) = refreshed {
                if let Ok(mut tw) = self.telemetry_watch.lock() {
                    *tw = Some(Arc::clone(&tel));
                }
                self.params = Some(params);
                self.telemetry = Some(tel);
                self.sb_trigger = Some(sb_trig);
                self.sb_play_state = sb_state;
                self.preview_tap = Some(tap);
            }
            if let Some(msg) = err_msg {
                self.show_toast(msg);
            }
        } else {
            match RizukaEngine::start(new_cfg) {
                Ok(eng) => {
                    let params = Arc::clone(eng.params());
                    let tel = Arc::clone(eng.telemetry());
                    let sb_trig = eng.soundboard_trigger();
                    let sb_state = eng.soundboard_play_state();
                    let tap = eng.preview_tap();
                    self.config
                        .apply_to_params(&params, self.ptt_held.load(Ordering::Relaxed));
                    if let Ok(mut tw) = self.telemetry_watch.lock() {
                        *tw = Some(Arc::clone(&tel));
                    }
                    let preload_trig = sb_trig.clone();
                    let preload_pads = self.config.pads.clone();
                    let preload_dir = self.sounds_dir.clone();
                    thread::spawn(move || {
                        sync_pads_via_trigger(&preload_trig, &preload_pads, &preload_dir);
                    });
                    self.params = Some(params);
                    self.telemetry = Some(tel);
                    self.sb_trigger = Some(sb_trig);
                    self.sb_play_state = sb_state;
                    self.preview_tap = Some(tap);
                    self.engine = Some(Arc::new(Mutex::new(eng)));
                    self.engine_error = None;
                }
                Err(e) => {
                    self.engine_error = Some(format!(
                        "{}: {e}",
                        l.t("Failed to start audio engine", "Gagal menyalakan mesin audio")
                    ))
                }
            }
        }
    }

    fn apply_selected_apps(&mut self) {
        if let Some(ref eng_arc) = self.engine
            && let Ok(mut guard) = eng_arc.lock()
        {
            guard.set_selected_apps(self.config.selected_app_exes.clone());
        }
        self.mark_dirty();
    }

    fn spawn_sound_decode(&mut self, path: PathBuf) {
        let l = self.config.language;
        if self.config.pads.len() >= MAX_SOUNDBOARD_SLOTS {
            self.show_toast(format!(
                "{} {MAX_SOUNDBOARD_SLOTS} {}",
                l.t("Max", "Maksimal"),
                l.t(
                    "soundboard sounds reached. Delete another pad first.",
                    "suara di soundboard. Hapus pad lain dulu."
                )
            ));
            return;
        }
        if !is_supported_audio_ext(&path) {
            self.show_toast(l.t(
                "Supported formats: WAV, MP3, OGG, FLAC",
                "Format didukung: WAV, MP3, OGG, FLAC",
            ));
            return;
        }
        let tx = self.bg_tx.clone();
        self.show_toast(l.t("Loading sound...", "Memuat suara..."));
        thread::spawn(move || {
            let res = decode_audio_file(&path, TARGET_SAMPLE_RATE).map_err(|e| e.to_string());
            let _ = tx.send(BgEvent::SoundDecoded { path, result: res });
        });
    }

    fn pick_and_add_sound_files(&mut self) {
        if let Some(paths) = rfd::FileDialog::new()
            .add_filter("Audio (WAV, MP3, OGG, FLAC)", &["wav", "mp3", "ogg", "flac"])
            .pick_files()
        {
            for path in paths {
                self.spawn_sound_decode(path);
            }
        }
    }

    fn remove_pad(&mut self, slot_id: u32) {
        let l = self.config.language;
        let removed_name = self
            .config
            .pads
            .iter()
            .find(|p| p.slot_id == slot_id)
            .map(|p| p.name.clone());
        self.config.pads.retain(|p| p.slot_id != slot_id);
        self.pad_flash_until.remove(&slot_id);
        if let Some(ref trig) = self.sb_trigger {
            trig.remove_pad(slot_id);
        }
        if self.config.pads.is_empty() {
            self.sb_delete_mode = false;
        }
        self.reload_hotkeys();
        self.mark_dirty();
        if let Some(name) = removed_name {
            self.show_toast(format!(
                "Pad \"{name}\" {}",
                l.t("deleted", "dihapus")
            ));
        } else {
            self.show_toast(l.t("Pad deleted", "Pad dihapus"));
        }
    }

    fn spawn_out2_preview_test(&mut self, ctx: &egui::Context) {
        let Some(tap) = self.preview_tap.clone() else {
            return;
        };
        if self.settings_state.preview_busy {
            return;
        }
        let l = self.config.language;
        self.settings_state.preview_busy = true;
        self.settings_state.preview_status = l
            .t(
                "Speak into your mic or play a soundboard clip for 4 seconds...",
                "Silakan bicara ke mic atau bunyikan soundboard selama 4 detik...",
            )
            .to_string();
        let mon_id = build_engine_config(&self.config, &self.inv).monitor_device_id;
        let tx = self.bg_tx.clone();
        let ctx_bg = ctx.clone();

        thread::spawn(move || {
            let frames = tap.record(Duration::from_secs(4));
            let res = if frames.is_empty() {
                Err(l
                    .t("Failed to record OUT 2 stream", "Gagal merekam jalur OUT 2")
                    .to_string())
            } else {
                play_stereo_preview_once(mon_id.as_deref(), &frames).map_err(|e| e.to_string())
            };
            let _ = tx.send(BgEvent::PreviewFinished(res));
            ctx_bg.request_repaint();
        });
    }

    fn process_background_events(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested()) && !self.really_quit {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.hidden_to_tray = true;
            self.watch_mixer_visible.store(false, Ordering::Relaxed);
        }

        if let Some(ref tray) = self.tray {
            for cmd in tray.drain_commands() {
                match cmd {
                    TrayCommand::OpenWindow => {
                        self.hidden_to_tray = false;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                        ctx.request_repaint();
                    }
                    TrayCommand::ToggleMuteMic => {
                        let l = self.config.language;
                        self.config.mic_muted = !self.config.mic_muted;
                        self.sync_mic_effective_mute();
                        self.mark_dirty();
                        self.show_toast(if self.config.mic_muted {
                            l.t("Mic muted", "Mic dibisukan")
                        } else {
                            l.t("Mic active", "Mic aktif")
                        });
                    }
                    TrayCommand::ToggleMuteVirtual => {
                        let l = self.config.language;
                        self.config.virtual_muted = !self.config.virtual_muted;
                        if let Some(ref params) = self.params {
                            params
                                .virtual_muted
                                .store(self.config.virtual_muted, Ordering::Relaxed);
                        }
                        self.mark_dirty();
                        self.show_toast(if self.config.virtual_muted {
                            l.t("Virtual mic muted", "Mic virtual dibisukan")
                        } else {
                            l.t("Virtual mic active", "Mic virtual aktif")
                        });
                    }
                    TrayCommand::QuitApp => {
                        self.really_quit = true;
                        self.flush_config_now();
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
            }
        }

        if let Some(ref mut tray) = self.tray {
            tray.sync_checks(self.config.mic_muted, self.config.virtual_muted);
            tray.sync_language(self.config.language);
        }

        while let Ok(ev) = self.bg_rx.try_recv() {
            let l = self.config.language;
            match ev {
                BgEvent::StartupReady {
                    inv,
                    engine,
                    params,
                    telemetry,
                    sb_trigger,
                    sb_play_state,
                    preview_tap,
                    engine_error,
                    hk_service,
                } => {
                    self.boot_pending = false;
                    self.inv = inv;
                    self.engine = engine;
                    self.params = params;
                    self.telemetry = telemetry;
                    self.sb_trigger = sb_trigger;
                    self.sb_play_state = sb_play_state;
                    self.preview_tap = preview_tap;
                    self.engine_error = engine_error;
                    self.hk_service = hk_service;
                    if let Some(ref params) = self.params {
                        self.config
                            .apply_to_params(params, self.ptt_held.load(Ordering::Relaxed));
                    }
                    if let Some(ref tel) = self.telemetry
                        && let Ok(mut tw) = self.telemetry_watch.lock()
                    {
                        *tw = Some(Arc::clone(tel));
                    }
                }
                BgEvent::HotkeyFired(HotkeyAction::TriggerPad(slot_id)) => {
                    self.pad_flash_until
                        .insert(slot_id, Instant::now() + Duration::from_millis(150));
                }
                BgEvent::HotkeyFired(HotkeyAction::StopAllSounds) => {
                    self.show_toast(l.t("All sounds stopped", "Semua suara dihentikan"));
                }
                BgEvent::HotkeyFired(HotkeyAction::MicHoldKey) => {}
                BgEvent::SoundDecoded { path, result } => match result {
                    Ok(samples) => {
                        let Some(slot_id) = self.config.next_pad_slot_id() else {
                            self.show_toast(format!(
                                "{} {MAX_SOUNDBOARD_SLOTS} {}",
                                l.t("Max", "Maksimal"),
                                l.t(
                                    "soundboard sounds reached. Delete another pad first.",
                                    "suara di soundboard. Hapus pad lain dulu."
                                )
                            ));
                            continue;
                        };
                        let name = path
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .map(|s| s.chars().take(14).collect::<String>())
                            .unwrap_or_else(|| format!("{} {}", l.t("Sound", "Suara"), slot_id + 1));
                        let decoded_bytes =
                            samples.len() * std::mem::size_of::<rizuka_engine::PcmFrame>();
                        if let Some(ref trig) = self.sb_trigger {
                            trig.load_pcm(slot_id, samples, 1.0, SoundPlayMode::StopIfPlaying);
                            if decoded_bytes > EAGER_MAX_DECODED_BYTES {
                                trig.mark_deferred_path(
                                    slot_id,
                                    path.clone(),
                                    1.0,
                                    SoundPlayMode::StopIfPlaying,
                                );
                            }
                        }
                        self.config.pads.push(PadConfig {
                            slot_id,
                            name: name.clone(),
                            builtin_file: None,
                            file_path: Some(path.to_string_lossy().into_owned()),
                            hotkey: String::new(),
                            volume_pct: 100,
                            mode: PadModeSetting::StopIfPlaying,
                        });
                        self.mark_dirty();
                        self.show_toast(format!("{}: {name}", l.t("Added", "Ditambahkan")));
                    }
                    Err(e) => {
                        self.show_toast(format!(
                            "{}: {e}",
                            l.t("Failed to load audio", "Gagal muat audio")
                        ));
                    }
                },
                BgEvent::PreviewFinished(res) => {
                    self.settings_state.preview_busy = false;
                    self.settings_state.preview_status = match res {
                        Ok(()) => l
                            .t(
                                "4-second recording finished playing to your headset!",
                                "Rekaman 4 detik selesai diputar ke headset Anda!",
                            )
                            .to_string(),
                        Err(e) => format!(
                            "{}: {e}",
                            l.t("OUT 2 record test failed", "Gagal tes rekam OUT 2")
                        ),
                    };
                }
            }
        }

        if self.last_sb_gc.elapsed() >= Duration::from_secs(2) {
            self.last_sb_gc = Instant::now();
            if let Some(ref trig) = self.sb_trigger {
                trig.collect_garbage();
            }
        }

        if let Some(since) = self.dirty_since
            && since.elapsed() >= Duration::from_millis(450)
        {
            self.flush_config_now();
        }
    }

    fn render_mixer(&mut self, ui: &mut egui::Ui, content_w: f32, pal: Palette) {
        let two_col = content_w >= 680.0;
        let dark_now = self.resolve_dark_mode(ui.ctx());
        let l = self.config.language;

        // 1. Header konsol ("Rizuka" + pil status kiri, "Settings" & "Theme" kanan)
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.label(egui::RichText::new("Rizuka").size(15.5).strong().color(pal.ink));
            if self.config.virtual_muted {
                status_pill(
                    ui,
                    l.t("Virtual mic muted", "Mic virtual dibisukan"),
                    true,
                    false,
                    pal,
                );
            } else if !self.inv.has_virtual_cable() {
                status_pill(
                    ui,
                    l.t("VB-Cable not active", "VB-Cable belum aktif"),
                    false,
                    true,
                    pal,
                );
            } else {
                status_pill(
                    ui,
                    l.t("Ready for Discord", "Siap ke Discord"),
                    false,
                    false,
                    pal,
                );
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let theme_lbl = if dark_now {
                    l.t("Theme: Dark", "Tema: Gelap")
                } else {
                    l.t("Theme: Light", "Tema: Terang")
                };
                if flat_link(ui, theme_lbl, pal.mut_, pal.ink, false).clicked() {
                    self.config.theme = if dark_now {
                        ThemePreference::Light
                    } else {
                        ThemePreference::Dark
                    };
                    self.mark_dirty();
                }
                ui.add_space(16.0);
                if flat_link(ui, l.t("Settings", "Pengaturan"), pal.mut_, pal.ink, false).clicked()
                {
                    self.sb_delete_mode = false;
                    self.settings_state.windows_startup = is_windows_startup_enabled();
                    self.inv.refresh_devices();
                    self.screen = ScreenMode::Settings;
                }
            });
        });

        ui.add_space(12.0);
        draw_divider(ui, content_w, pal);
        ui.add_space(16.0);

        if let Some(ref err) = self.engine_error {
            ui.label(egui::RichText::new(err).size(13.0).color(pal.bad));
            ui.add_space(12.0);
        }

        if two_col {
            let divider_gap = 33.0;
            let left_w = ((content_w - divider_gap) * 0.51).floor();
            let right_w = (content_w - divider_gap - left_w).max(240.0);

            let mut left_rect = egui::Rect::NOTHING;
            let mut right_rect = egui::Rect::NOTHING;

            let col_h = ui.available_height().max(300.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                left_rect = ui
                    .allocate_ui_with_layout(
                        Vec2::new(left_w, col_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| self.render_mixer_left_col(ui, left_w, false, pal),
                    )
                    .response
                    .rect;

                ui.add_space(divider_gap);

                right_rect = ui
                    .allocate_ui_with_layout(
                        Vec2::new(right_w, col_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| self.render_mixer_right_col(ui, right_w, false, true, pal),
                    )
                    .response
                    .rect;
            });

            let div_x = left_rect.right() + divider_gap * 0.5;
            let div_top = left_rect.top().min(right_rect.top());
            let div_bottom = left_rect.bottom().max(right_rect.bottom());
            if div_bottom > div_top {
                ui.painter().line_segment(
                    [egui::Pos2::new(div_x, div_top), egui::Pos2::new(div_x, div_bottom)],
                    Stroke::new(1.0, pal.line),
                );
            }
        } else {
            let narrow = content_w < 440.0;
            self.render_mixer_left_col(ui, content_w, narrow, pal);
            ui.add_space(14.0);
            draw_divider(ui, content_w, pal);
            ui.add_space(16.0);
            self.render_mixer_right_col(ui, content_w, narrow, false, pal);
        }
    }

    fn render_mixer_left_col(
        &mut self,
        ui: &mut egui::Ui,
        col_w: f32,
        narrow: bool,
        pal: Palette,
    ) {
        // Input Section (Mic + Aplikasi)
        ui.label(egui::RichText::new("Input").size(13.0).color(pal.mut_));
        ui.add_space(6.0);
        draw_divider(ui, col_w, pal);
        self.render_mic_row(ui, col_w, narrow, pal);
        draw_divider(ui, col_w, pal);
        self.render_app_row(ui, col_w, narrow, pal);

        ui.add_space(16.0);

        // Output Section (Monitor + Mic Virtual)
        ui.label(egui::RichText::new("Output").size(13.0).color(pal.mut_));
        ui.add_space(6.0);
        draw_divider(ui, col_w, pal);
        self.render_monitor_row(ui, col_w, narrow, pal);
        draw_divider(ui, col_w, pal);
        self.render_virtual_row(ui, col_w, narrow, pal);
    }

    fn render_mixer_right_col(
        &mut self,
        ui: &mut egui::Ui,
        col_w: f32,
        narrow: bool,
        two_col: bool,
        pal: Palette,
    ) {
        // Voice (8 preset Voice Changer dalam grid 4×2)
        let l = self.config.language;
        let cur_preset = VoicePreset::from_u8(self.config.voice_preset);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(l.t("Voice", "Suara"))
                    .size(13.0)
                    .color(pal.mut_),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(format!(
                        "{}: {}",
                        l.t("Active", "Aktif"),
                        l.voice_name(cur_preset)
                    ))
                    .size(12.0)
                    .color(pal.mut_),
                );
            });
        });
        ui.add_space(6.0);
        draw_divider(ui, col_w, pal);
        ui.add_space(10.0);

        let vcols = if narrow { 2 } else { 4 };
        let vgap = 7.0;
        let btn_w = ((col_w - vgap * (vcols as f32 - 1.0)) / vcols as f32).floor();
        let mut idx = 0;
        while idx < VoicePreset::ALL.len() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = vgap;
                for c in 0..vcols {
                    if let Some(&vp) = VoicePreset::ALL.get(idx + c) {
                        let active = vp == cur_preset;
                        let vp_name = l.voice_name(vp);
                        if studio_voice_button(ui, btn_w, vp_name, active, pal).clicked() && !active
                        {
                            self.config.voice_preset = vp.as_u8();
                            if let Some(ref params) = self.params {
                                params.set_voice_preset(vp);
                            }
                            self.mark_dirty();
                            self.show_toast(format!("{}: {vp_name}", l.t("Voice", "Suara")));
                        }
                    }
                }
            });
            idx += vcols;
            if idx < VoicePreset::ALL.len() {
                ui.add_space(vgap);
            }
        }

        ui.add_space(18.0);

        // Soundboard
        let pad_count = self.config.pads.len();
        let sb_title = if pad_count > 6 {
            format!("Soundboard ({pad_count})")
        } else {
            "Soundboard".to_string()
        };
        let mut header_add_clicked = false;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(sb_title).size(13.0).color(pal.mut_));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !self.config.pads.is_empty() {
                    let (del_lbl, del_col, del_hover) = if self.sb_delete_mode {
                        (l.t("Done", "Selesai"), pal.bad, pal.ink)
                    } else {
                        (l.t("Delete", "Hapus"), pal.mut_, pal.bad)
                    };
                    if flat_link(ui, del_lbl, del_col, del_hover, self.sb_delete_mode).clicked() {
                        self.sb_delete_mode = !self.sb_delete_mode;
                    }
                    ui.add_space(12.0);
                }
                if flat_link(ui, l.t("+ Add", "+ Tambah"), pal.acc, pal.ink, false).clicked() {
                    header_add_clicked = true;
                }
            });
        });
        if header_add_clicked {
            self.sb_delete_mode = false;
            self.pick_and_add_sound_files();
        }
        ui.add_space(6.0);
        draw_divider(ui, col_w, pal);
        self.render_soundboard_header(ui, col_w, narrow, pal);
        self.render_soundboard_grid(ui, col_w, narrow, two_col, pal);
    }

    #[allow(clippy::too_many_arguments)]
    fn render_slot_row(
        ui: &mut egui::Ui,
        content_w: f32,
        narrow: bool,
        pal: Palette,
        name: &str,
        id_tag: &str,
        vol: &mut u8,
        max_pct: u8,
        meter: f32,
        muted: bool,
        btn_label: &str,
        danger_style: bool,
        render_sub_opt: impl FnOnce(&mut egui::Ui),
        render_under_ctl: impl FnOnce(&mut egui::Ui),
    ) -> (bool, bool) {
        let mut vol_changed = false;
        let mut btn_clicked = false;
        let pct_col = if *vol > 100 { pal.warn } else { pal.mut_ };

        ui.add_space(10.0);
        if narrow {
            let ctl_w = (content_w - 40.0 - 56.0 - 20.0).max(60.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                ui.allocate_ui_with_layout(
                    Vec2::new(ctl_w, 36.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.label(egui::RichText::new(name).size(14.0).color(pal.ink));
                        render_sub_opt(ui);
                    },
                );
                ui.allocate_ui_with_layout(
                    Vec2::new(40.0, 28.0),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        ui.label(
                            egui::RichText::new(format!("{vol}%"))
                                .size(13.0)
                                .color(pct_col),
                        );
                    },
                );
                if flat_action_button(ui, btn_label, 56.0, muted, danger_style, pal).clicked() {
                    btn_clicked = true;
                }
            });
            ui.add_space(6.0);
            if ui
                .push_id(id_tag, |ui| {
                    flat_slider_range(ui, content_w, vol, max_pct, pal)
                })
                .inner
                .changed()
            {
                vol_changed = true;
            }
            ui.add_space(6.0);
            vu_meter_bar(ui, content_w, meter, pal);
            render_under_ctl(ui);
        } else {
            let left_w = 120.0;
            let pct_w = 40.0;
            let btn_w = 56.0;
            let gap = 10.0;
            let ctl_w = (content_w - left_w - pct_w - btn_w - gap * 3.0).max(76.0);

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.allocate_ui_with_layout(
                    Vec2::new(left_w, 38.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_min_width(left_w);
                        ui.set_max_width(left_w);
                        ui.label(egui::RichText::new(name).size(14.0).color(pal.ink));
                        render_sub_opt(ui);
                    },
                );
                ui.allocate_ui_with_layout(
                    Vec2::new(ctl_w, 34.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_min_width(ctl_w);
                        ui.set_max_width(ctl_w);
                        ui.add_space(3.0);
                        if ui
                            .push_id(id_tag, |ui| flat_slider_range(ui, ctl_w, vol, max_pct, pal))
                            .inner
                            .changed()
                        {
                            vol_changed = true;
                        }
                        ui.add_space(6.0);
                        vu_meter_bar(ui, ctl_w, meter, pal);
                    },
                );
                ui.allocate_ui_with_layout(
                    Vec2::new(pct_w, 28.0),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        ui.set_min_width(pct_w);
                        ui.set_max_width(pct_w);
                        ui.label(
                            egui::RichText::new(format!("{vol}%"))
                                .size(13.0)
                                .color(pct_col),
                        );
                    },
                );
                if flat_action_button(ui, btn_label, btn_w, muted, danger_style, pal).clicked() {
                    btn_clicked = true;
                }
            });
            render_under_ctl(ui);
        }
        ui.add_space(10.0);
        (vol_changed, btn_clicked)
    }

    fn render_mic_row(&mut self, ui: &mut egui::Ui, content_w: f32, narrow: bool, pal: Palette) {
        let l = self.config.language;
        let mut vol = self.config.mic_volume_pct;
        let nc_mode = NoiseCancelMode::from(self.config.noise_cancel_mode);
        let mut cycle_nc = false;
        let eff_muted = self
            .params
            .as_ref()
            .map(|p| p.mic_muted.load(Ordering::Relaxed))
            .unwrap_or(self.config.mic_muted);
        let ptt_tag = match self.config.mic_hotkey_mode {
            MicHotkeyMode::Normal => "",
            MicHotkeyMode::PushToTalk => " · PTT",
            MicHotkeyMode::PushToMute => " · PTM",
        };
        let meter = self.meters.mic;
        let sub_text = format!(
            "{}: {}{ptt_tag}",
            l.t("Cleaner", "Pembersih"),
            l.noise_cancel_name(nc_mode)
        );
        let sub_col = if nc_mode.is_enabled() {
            pal.acc
        } else {
            pal.mut_
        };

        let (vol_changed, mute_clicked) = Self::render_slot_row(
            ui,
            content_w,
            narrow,
            pal,
            "Mic",
            "slider_mic",
            &mut vol,
            MIC_MAX_VOLUME_PCT,
            meter,
            eff_muted,
            l.t("Mute", "Bisu"),
            false,
            |ui| {
                let resp = flat_link(ui, &sub_text, sub_col, pal.ink, false).on_hover_text(l.t(
                    "Click to switch Noise Cancelling: Off -> Low -> Mid -> High",
                    "Klik untuk ganti mode Peredam Bising: Mati -> Rendah -> Sedang -> Tinggi",
                ));
                if resp.clicked() {
                    cycle_nc = true;
                }
            },
            |_| {},
        );

        if vol_changed {
            self.config.mic_volume_pct = vol;
            if let Some(ref params) = self.params {
                params.mic_volume_pct.store(vol, Ordering::Relaxed);
            }
            self.mark_dirty();
        }
        if cycle_nc {
            let next = nc_mode.next();
            self.config.noise_cancel_mode = NoiseCancelSetting::from(next);
            if let Some(ref params) = self.params {
                params.set_noise_cancel_mode(next);
            }
            self.mark_dirty();
            self.show_toast(format!(
                "{}: {}",
                l.t("Noise Cancelling", "Peredam Bising"),
                l.noise_cancel_name(next)
            ));
        }
        if mute_clicked {
            self.config.mic_muted = !self.config.mic_muted;
            self.sync_mic_effective_mute();
            self.mark_dirty();
            self.show_toast(if self.config.mic_muted {
                l.t("Mic muted", "Mic dibisukan")
            } else {
                l.t("Mic active", "Mic aktif")
            });
        }
    }

    fn render_app_row(&mut self, ui: &mut egui::Ui, content_w: f32, narrow: bool, pal: Palette) {
        let l = self.config.language;
        let mut vol = self.config.app_volume_pct;
        let muted = self.config.app_muted;
        let meter = self.meters.app;
        let mut open_picker = false;

        let sub_label = if !self.inv.loopback_supported {
            l.t("Needs Win 10 2004+", "Perlu Win 10 2004+").to_string()
        } else if self.config.selected_app_exes.is_empty() {
            l.t("Pick apps", "Pilih aplikasi").to_string()
        } else {
            let names: Vec<String> = self
                .config
                .selected_app_exes
                .iter()
                .map(|e| e.strip_suffix(".exe").unwrap_or(e).to_string())
                .collect();
            let joined = names.join(", ");
            if joined.chars().count() > 16 {
                let short: String = joined.chars().take(14).collect();
                format!("{short}..")
            } else {
                joined
            }
        };
        let sub_col = if self.config.selected_app_exes.is_empty() {
            pal.mut_
        } else {
            pal.acc
        };

        let (vol_changed, mute_clicked) = Self::render_slot_row(
            ui,
            content_w,
            narrow,
            pal,
            l.t("Apps", "Aplikasi"),
            "slider_app",
            &mut vol,
            100,
            meter,
            muted,
            l.t("Mute", "Bisu"),
            false,
            |ui| {
                if flat_link(ui, &sub_label, sub_col, pal.ink, false).clicked()
                    && self.inv.loopback_supported
                {
                    open_picker = true;
                }
            },
            |_| {},
        );

        if open_picker {
            self.inv.refresh_apps();
            self.show_app_picker = true;
        }
        if vol_changed {
            self.config.app_volume_pct = vol;
            if let Some(ref params) = self.params {
                params.app_volume_pct.store(vol, Ordering::Relaxed);
            }
            self.mark_dirty();
        }
        if mute_clicked {
            self.config.app_muted = !self.config.app_muted;
            if let Some(ref params) = self.params {
                params
                    .app_muted
                    .store(self.config.app_muted, Ordering::Relaxed);
            }
            self.mark_dirty();
            self.show_toast(if self.config.app_muted {
                l.t("App audio muted", "Suara aplikasi dibisukan")
            } else {
                l.t("App audio active", "Suara aplikasi aktif")
            });
        }
    }

    fn render_monitor_row(&mut self, ui: &mut egui::Ui, content_w: f32, narrow: bool, pal: Palette) {
        let l = self.config.language;
        let mut vol = self.config.monitor_volume_pct;
        let muted = self.config.monitor_muted;
        let meter = self.meters.mon;
        let mut hear_me = self.config.hear_me;
        let mut hear_sb = self.config.hear_soundboard;
        let mut hear_me_changed = false;
        let mut hear_sb_changed = false;

        let (vol_changed, mute_clicked) = Self::render_slot_row(
            ui,
            content_w,
            narrow,
            pal,
            "Monitor",
            "slider_mon",
            &mut vol,
            100,
            meter,
            muted,
            l.t("Mute", "Bisu"),
            false,
            |_| {},
            |ui| {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if !narrow {
                        ui.add_space(130.0);
                    }
                    ui.spacing_mut().item_spacing.x = 14.0;
                    if ui
                        .checkbox(&mut hear_me, l.t("Hear myself", "Dengar suaraku"))
                        .changed()
                    {
                        hear_me_changed = true;
                    }
                    if ui
                        .checkbox(&mut hear_sb, l.t("Hear soundboard", "Dengar soundboard"))
                        .changed()
                    {
                        hear_sb_changed = true;
                    }
                });
            },
        );

        if vol_changed {
            self.config.monitor_volume_pct = vol;
            if let Some(ref params) = self.params {
                params.monitor_volume_pct.store(vol, Ordering::Relaxed);
            }
            self.mark_dirty();
        }
        if mute_clicked {
            self.config.monitor_muted = !self.config.monitor_muted;
            if let Some(ref params) = self.params {
                params
                    .monitor_muted
                    .store(self.config.monitor_muted, Ordering::Relaxed);
            }
            self.mark_dirty();
        }
        if hear_me_changed {
            self.config.hear_me = hear_me;
            if let Some(ref params) = self.params {
                params.hear_me.store(hear_me, Ordering::Relaxed);
            }
            self.mark_dirty();
            self.show_toast(if hear_me {
                l.t("Hearing yourself", "Kamu mendengar suaramu")
            } else {
                l.t("Not hearing yourself", "Suaramu tidak didengar")
            });
        }
        if hear_sb_changed {
            self.config.hear_soundboard = hear_sb;
            if let Some(ref params) = self.params {
                params.hear_soundboard.store(hear_sb, Ordering::Relaxed);
            }
            self.mark_dirty();
            self.show_toast(if hear_sb {
                l.t("Soundboard heard in monitor", "Soundboard terdengar di monitor")
            } else {
                l.t("Soundboard muted in monitor", "Soundboard tidak terdengar")
            });
        }
    }

    fn render_virtual_row(&mut self, ui: &mut egui::Ui, content_w: f32, narrow: bool, pal: Palette) {
        let l = self.config.language;
        let mut vol = self.config.virtual_volume_pct;
        let muted = self.config.virtual_muted;
        let meter = self.meters.virt;
        let sub_text = if self.inv.has_virtual_cable() {
            l.t("Panic button", "Tombol panik")
        } else {
            l.t("Panic button (sim)", "Tombol panik (simulasi)")
        };

        let (vol_changed, panic_clicked) = Self::render_slot_row(
            ui,
            content_w,
            narrow,
            pal,
            l.t("Virtual mic", "Mic virtual"),
            "slider_virt",
            &mut vol,
            100,
            meter,
            muted,
            l.t("Panic", "Panik"),
            true,
            |ui| {
                ui.label(egui::RichText::new(sub_text).size(12.5).color(pal.mut_));
            },
            |_| {},
        );

        if vol_changed {
            self.config.virtual_volume_pct = vol;
            if let Some(ref params) = self.params {
                params.virtual_volume_pct.store(vol, Ordering::Relaxed);
            }
            self.mark_dirty();
        }
        if panic_clicked {
            self.config.virtual_muted = !self.config.virtual_muted;
            if let Some(ref params) = self.params {
                params
                    .virtual_muted
                    .store(self.config.virtual_muted, Ordering::Relaxed);
            }
            self.mark_dirty();
            self.show_toast(if self.config.virtual_muted {
                l.t("Virtual mic muted", "Mic virtual dibisukan")
            } else {
                l.t("Virtual mic active", "Mic virtual aktif")
            });
        }
    }

    fn render_soundboard_header(
        &mut self,
        ui: &mut egui::Ui,
        content_w: f32,
        narrow: bool,
        pal: Palette,
    ) {
        let l = self.config.language;
        let mut sb_vol = self.config.soundboard_volume_pct;
        let mut vol_changed = false;
        let mut stop_clicked = false;
        let stop_lbl = l.t("Stop all", "Stop semua");

        ui.add_space(10.0);
        if narrow {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Volume").size(13.0).color(pal.mut_));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if flat_action_button(ui, stop_lbl, 88.0, false, true, pal).clicked() {
                        stop_clicked = true;
                    }
                });
            });
            ui.add_space(6.0);
            if flat_slider(ui, content_w, &mut sb_vol, pal).changed() {
                vol_changed = true;
            }
        } else {
            let label_w = 48.0;
            let pct_w = 36.0;
            let stop_w = 88.0;
            let gap = 10.0;
            let slider_w = (content_w - label_w - pct_w - stop_w - gap * 3.0).max(80.0);

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.allocate_ui_with_layout(
                    Vec2::new(label_w, 28.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.label(egui::RichText::new("Volume").size(13.0).color(pal.mut_));
                    },
                );
                if flat_slider(ui, slider_w, &mut sb_vol, pal).changed() {
                    vol_changed = true;
                }
                ui.allocate_ui_with_layout(
                    Vec2::new(pct_w, 28.0),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        ui.label(
                            egui::RichText::new(format!("{sb_vol}%"))
                                .size(13.0)
                                .color(pal.mut_),
                        );
                    },
                );
                if flat_action_button(ui, stop_lbl, stop_w, false, true, pal).clicked() {
                    stop_clicked = true;
                }
            });
        }
        ui.add_space(10.0);

        if vol_changed {
            self.config.soundboard_volume_pct = sb_vol;
            if let Some(ref params) = self.params {
                params.soundboard_volume_pct.store(sb_vol, Ordering::Relaxed);
            }
            self.mark_dirty();
        }
        if stop_clicked {
            if let Some(ref trig) = self.sb_trigger {
                trig.stop_all();
            }
            self.show_toast(l.t("All sounds stopped", "Semua suara dihentikan"));
        }
    }

    fn render_soundboard_grid(
        &mut self,
        ui: &mut egui::Ui,
        content_w: f32,
        narrow: bool,
        two_col: bool,
        pal: Palette,
    ) {
        let l = self.config.language;
        let cols = if narrow { 2 } else { 3 };
        let gap = 7.0;
        let now = Instant::now();
        let hovering_drop = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());

        if self.sb_delete_mode {
            ui.label(
                egui::RichText::new(l.t(
                    "Delete mode active — click a pad to remove it (or click Done).",
                    "Mode hapus aktif — klik pad untuk menghapusnya (atau klik Selesai).",
                ))
                .size(12.0)
                .color(pal.bad),
            );
            ui.add_space(6.0);
        }

        // Kotak cari cepat selalu tampil di atas grid pad Soundboard.
        ui.horizontal(|ui| {
            let clear_w = if self.sb_search.is_empty() { 0.0 } else { 50.0 };
            let edit_w = (content_w - clear_w).max(120.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.sb_search)
                    .hint_text(l.t("Search sound or hotkey...", "Cari suara atau hotkey..."))
                    .desired_width(edit_w),
            );
            if !self.sb_search.is_empty()
                && flat_link(ui, l.t("Clear", "Reset"), pal.mut_, pal.ink, false).clicked()
            {
                self.sb_search.clear();
            }
        });
        ui.add_space(8.0);

        let query_trimmed = self.sb_search.trim();
        self.sb_filtered_cache.clear();
        let use_filter = !query_trimmed.is_empty();
        if use_filter {
            let query = query_trimmed.to_ascii_lowercase();
            self.sb_filtered_cache.extend(
                self.config
                    .pads
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| {
                        p.name.to_ascii_lowercase().contains(&query)
                            || p.hotkey.to_ascii_lowercase().contains(&query)
                    })
                    .map(|(i, _)| i),
            );
        }

        let visible_pad_count = if use_filter {
            self.sb_filtered_cache.len()
        } else {
            self.config.pads.len()
        };
        let show_add_tile = !use_filter && !self.sb_delete_mode;
        let total_items = visible_pad_count + usize::from(show_add_tile);
        let mut clicked_slot: Option<u32> = None;
        let mut delete_slot: Option<u32> = None;
        let mut edit_pad_req: Option<PadConfig> = None;
        let mut add_clicked = false;

        let mut playing_by_slot = [false; MAX_SOUNDBOARD_SLOTS];
        if let Some(ref ps) = self.sb_play_state
            && ps.any_playing()
        {
            for p in &self.config.pads {
                let sid = p.slot_id as usize;
                if sid < MAX_SOUNDBOARD_SLOTS {
                    playing_by_slot[sid] = ps.is_slot_playing(p.slot_id);
                }
            }
        }

        let drop_frame = if hovering_drop {
            egui::Frame::new()
                .stroke(Stroke::new(1.5, pal.acc))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::same(6))
        } else {
            egui::Frame::new().inner_margin(Margin::ZERO)
        };

        // Area pad punya scroll sendiri memakai sisa tinggi kolom kanan yang pas,
        // sehingga tidak ada scroll bar ganda di luar jendela utama.
        let scroll_h = if two_col {
            (ui.available_height() - 26.0).max(160.0)
        } else {
            260.0
        };
        let delete_mode = self.sb_delete_mode;

        drop_frame.show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("sb_pads_scroll")
                .min_scrolled_height(scroll_h)
                .max_height(scroll_h)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    if total_items == 0 {
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(format!(
                                "{} \"{}\".",
                                l.t("No sounds matching", "Tidak ada suara yang cocok dengan"),
                                self.sb_search.trim()
                            ))
                            .size(12.5)
                            .color(pal.mut_),
                        );
                        return;
                    }

                    let avail_w = ui.available_width().max(120.0);
                    let cell_w = ((avail_w - gap * (cols as f32 - 1.0)) / cols as f32).floor();

                    let mut idx = 0;
                    while idx < total_items {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            for col in 0..cols {
                                let item_idx = idx + col;
                                let pad_idx_opt = if use_filter {
                                    self.sb_filtered_cache.get(item_idx).copied()
                                } else if item_idx < self.config.pads.len() {
                                    Some(item_idx)
                                } else {
                                    None
                                };
                                if let Some(pad_idx) = pad_idx_opt {
                                    let pad = &self.config.pads[pad_idx];
                                    let hit = self
                                        .pad_flash_until
                                        .get(&pad.slot_id)
                                        .is_some_and(|t| *t > now);
                                    let sid = pad.slot_id as usize;
                                    let playing =
                                        sid < MAX_SOUNDBOARD_SLOTS && playing_by_slot[sid];
                                    let resp = flat_sound_pad(
                                        ui,
                                        cell_w,
                                        &pad.name,
                                        &pad.hotkey,
                                        hit,
                                        playing,
                                        false,
                                        delete_mode,
                                        pal,
                                    );
                                    if resp.clicked() {
                                        if delete_mode {
                                            delete_slot = Some(pad.slot_id);
                                        } else {
                                            clicked_slot = Some(pad.slot_id);
                                        }
                                    } else if resp.secondary_clicked() {
                                        edit_pad_req = Some(pad.clone());
                                    }
                                } else if show_add_tile && item_idx == visible_pad_count {
                                    let resp = flat_sound_pad(
                                        ui,
                                        cell_w,
                                        l.t("+ Add sound", "+ Tambah suara"),
                                        "",
                                        false,
                                        false,
                                        true,
                                        false,
                                        pal,
                                    );
                                    if resp.clicked() {
                                        add_clicked = true;
                                    }
                                }
                            }
                        });
                        idx += cols;
                        if idx < total_items {
                            ui.add_space(gap);
                        }
                    }
                });
        });

        ui.add_space(6.0);
        if hovering_drop {
            ui.label(
                egui::RichText::new(l.t(
                    "Drop .wav/.mp3/.ogg/.flac files to add to soundboard",
                    "Lepaskan file .wav/.mp3/.ogg/.flac untuk ditambahkan ke soundboard",
                ))
                .size(12.0)
                .color(pal.acc),
            );
        } else {
            ui.label(
                egui::RichText::new(l.t(
                    "Drag & drop audio files here · Right-click a pad to edit",
                    "Drag & drop file audio ke sini · Klik kanan pad untuk atur",
                ))
                .size(11.5)
                .color(pal.mut_),
            );
        }

        if let Some(slot_id) = delete_slot {
            self.remove_pad(slot_id);
        } else if let Some(slot_id) = clicked_slot {
            let show_loading = if let Some(ref trig) = self.sb_trigger {
                let unloaded = !trig.is_slot_loaded(slot_id);
                trig.trigger_pad(slot_id);
                unloaded
            } else {
                false
            };
            if show_loading {
                self.show_toast(l.t("Loading sound...", "Memuat suara..."));
            }
            self.pad_flash_until
                .insert(slot_id, Instant::now() + Duration::from_millis(150));
        }

        if let Some(pad) = edit_pad_req {
            self.editing_pad = Some(EditingPadState {
                slot_id: pad.slot_id,
                name: pad.name,
                hotkey: pad.hotkey,
                volume_pct: pad.volume_pct,
                mode: pad.mode,
                capturing_hotkey: false,
            });
        }

        if add_clicked {
            self.pick_and_add_sound_files();
        }

        let dropped: Vec<PathBuf> = ui
            .ctx()
            .input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        for p in dropped {
            self.spawn_sound_decode(p);
        }
    }

    fn render_popups(&mut self, ctx: &egui::Context, pal: Palette) {
        let l = self.config.language;
        let any_popup = self.show_app_picker || self.editing_pad.is_some();
        let backdrop_clicked = if any_popup {
            render_modal_backdrop(ctx, pal)
        } else {
            false
        };

        if self.show_app_picker {
            let outcome = render_app_picker_modal(
                ctx,
                pal,
                l,
                &self.inv.apps,
                &mut self.config.selected_app_exes,
                backdrop_clicked,
            );
            if outcome.closed {
                self.show_app_picker = false;
            }
            if outcome.refresh_requested {
                self.inv.refresh_apps();
            }
            if outcome.apps_changed {
                self.apply_selected_apps();
            }
        }

        if let Some(mut edit) = self.editing_pad.take() {
            match render_edit_pad_modal(ctx, pal, l, &mut edit, backdrop_clicked) {
                EditPadOutcome::Delete => self.remove_pad(edit.slot_id),
                EditPadOutcome::Save => {
                    if let Some(p) = self
                        .config
                        .pads
                        .iter_mut()
                        .find(|p| p.slot_id == edit.slot_id)
                    {
                        let trimmed = edit.name.trim();
                        if !trimmed.is_empty() {
                            p.name = trimmed.chars().take(16).collect();
                        }
                        p.hotkey = edit.hotkey.clone();
                        p.volume_pct = edit.volume_pct;
                        p.mode = edit.mode;
                    }
                    if let Some(ref trig) = self.sb_trigger {
                        trig.update_pad(
                            edit.slot_id,
                            perceptual_pct_to_gain(edit.volume_pct),
                            SoundPlayMode::from(edit.mode),
                        );
                    }
                    self.reload_hotkeys();
                    self.mark_dirty();
                    self.show_toast(l.t("Pad updated", "Pad diperbarui"));
                }
                EditPadOutcome::Open => {
                    self.editing_pad = Some(edit);
                }
                EditPadOutcome::Closed => {}
            }
        }
    }

    fn render_toast(&self, ctx: &egui::Context, pal: Palette) {
        let Some(until) = self.toast_until else {
            return;
        };
        if Instant::now() >= until || self.toast_text.is_empty() {
            return;
        }
        egui::Area::new(egui::Id::unique("rizuka_toast"))
            .order(egui::Order::Tooltip)
            .anchor(egui::Align2::CENTER_BOTTOM, Vec2::new(0.0, -20.0))
            .interactable(false)
            .show(ctx, |ui| {
                let font = egui::FontId::new(13.0, egui::FontFamily::Proportional);
                let galley = ui.fonts_mut(|f| {
                    f.layout_no_wrap(self.toast_text.clone(), font.clone(), pal.inv)
                });
                let pad_x = 14.0;
                let pad_y = 7.0;
                let size = Vec2::new(galley.size().x + pad_x * 2.0, galley.size().y + pad_y * 2.0);
                let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                let painter = ui.painter();
                painter.rect_filled(rect, CornerRadius::same(6), pal.ink);
                painter.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    &self.toast_text,
                    font,
                    pal.inv,
                );
            });
    }
}

impl eframe::App for RizukaApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        let dark = self.last_applied_dark.unwrap_or(true);
        let c = Palette::from_dark(dark).panel;
        egui::Rgba::from(c).to_array()
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.apply_active_theme(ctx);
        self.process_background_events(ctx);
        let (minimized, visible) = ctx.input(|i| {
            let vp = i.viewport();
            (vp.minimized.unwrap_or(false), vp.visible().unwrap_or(true))
        });
        let mixer_visible =
            !minimized && visible && !self.hidden_to_tray && self.screen == ScreenMode::Mixer;
        if !mixer_visible {
            self.meters = SmoothedMeters::default();
        }
        self.watch_mixer_visible
            .store(mixer_visible, Ordering::Relaxed);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        let visible = ctx.input(|i| i.viewport().visible().unwrap_or(true));
        if minimized || !visible || self.hidden_to_tray {
            self.watch_mixer_visible.store(false, Ordering::Relaxed);
            return;
        }
        self.watch_mixer_visible
            .store(self.screen == ScreenMode::Mixer, Ordering::Relaxed);

        let pal = self.current_palette(&ctx);

        // Baca puncak VU meter langsung via atomic (tanpa mengunci mutex engine).
        if let Some(ref t) = self.telemetry {
            self.meters.update(
                scale_meter_level(t.in1_mic_peak()),
                scale_meter_level(t.in2_app_peak()),
                scale_meter_level(t.out1_mon_peak()),
                scale_meter_level(t.out2_virt_peak()),
            );
        }

        let avail_w = ui.available_width();
        let pad_x = if avail_w < 520.0 { 14 } else { 20 };
        let pad_y = if avail_w < 520.0 { 14 } else { 16 };
        let max_content_w = if self.screen == ScreenMode::Mixer {
            920.0
        } else {
            620.0
        };

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(pal.panel).inner_margin(Margin::symmetric(pad_x, pad_y)))
            .show(ui, |ui| {
                let inner_w = ui.available_width().min(max_content_w);
                let side_margin = ((ui.available_width() - inner_w) * 0.5).max(0.0);

                // Pada tampilan Mixer 2 kolom, tidak perlu ScrollArea luar agar scroll bar hanya muncul di Soundboard.
                if self.screen == ScreenMode::Mixer && inner_w >= 680.0 {
                    let full_h = ui.available_height();
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        if side_margin > 0.0 {
                            ui.add_space(side_margin);
                        }
                        ui.allocate_ui_with_layout(
                            Vec2::new(inner_w, full_h),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                self.render_mixer(ui, inner_w, pal);
                            },
                        );
                    });
                } else {
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let inner_w = ui.available_width().min(max_content_w);
                            let side_margin = ((ui.available_width() - inner_w) * 0.5).max(0.0);
                            ui.horizontal(|ui| {
                                if side_margin > 0.0 {
                                    ui.add_space(side_margin);
                                }
                                ui.allocate_ui_with_layout(
                                    Vec2::new(inner_w, 0.0),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| match self.screen {
                                        ScreenMode::Wizard => {
                                            match render_wizard(
                                                ui,
                                                inner_w,
                                                pal,
                                                &mut self.wizard_state,
                                                &mut self.config,
                                                &self.inv,
                                                self.boot_pending,
                                            ) {
                                                WizardOutput::None => {}
                                                WizardOutput::RefreshDevices => {
                                                    self.inv.refresh_devices();
                                                    self.restart_engine_from_config();
                                                }
                                                WizardOutput::RefreshApps => self.inv.refresh_apps(),
                                                WizardOutput::DevicesChanged => {
                                                    self.restart_engine_from_config();
                                                    self.mark_dirty();
                                                }
                                                WizardOutput::AppsChanged => {
                                                    self.apply_selected_apps()
                                                }
                                                WizardOutput::LanguageChanged => {
                                                    if let Some(ref mut tray) = self.tray {
                                                        tray.sync_language(self.config.language);
                                                    }
                                                    self.mark_dirty();
                                                }
                                                WizardOutput::Finished => {
                                                    self.config.wizard_completed = true;
                                                    self.flush_config_now();
                                                    self.screen = ScreenMode::Mixer;
                                                }
                                            }
                                        }
                                        ScreenMode::Mixer => {
                                            self.render_mixer(ui, inner_w, pal);
                                        }
                                        ScreenMode::Settings => {
                                            match render_settings(
                                                ui,
                                                inner_w,
                                                pal,
                                                &mut self.settings_state,
                                                &mut self.config,
                                                &self.inv,
                                            ) {
                                                SettingsOutput::None => {}
                                                SettingsOutput::Back => {
                                                    self.screen = ScreenMode::Mixer;
                                                }
                                                SettingsOutput::DevicesOrBufferChanged => {
                                                    self.restart_engine_from_config();
                                                    self.mark_dirty();
                                                    let l = self.config.language;
                                                    self.show_toast(l.t(
                                                        "Audio engine updated",
                                                        "Mesin audio diperbarui",
                                                    ));
                                                }
                                                SettingsOutput::NoiseCancelChanged => {
                                                    let mode = NoiseCancelMode::from(
                                                        self.config.noise_cancel_mode,
                                                    );
                                                    if let Some(ref params) = self.params {
                                                        params.set_noise_cancel_mode(mode);
                                                    }
                                                    self.mark_dirty();
                                                    let l = self.config.language;
                                                    self.show_toast(format!(
                                                        "{}: {}",
                                                        l.t("Noise Cancelling", "Peredam Bising"),
                                                        l.noise_cancel_name(mode)
                                                    ));
                                                }
                                                SettingsOutput::HotkeysChanged => {
                                                    self.reload_hotkeys();
                                                    self.sync_mic_effective_mute();
                                                    self.mark_dirty();
                                                }
                                                SettingsOutput::RefreshDevices => {
                                                    self.inv.refresh_devices();
                                                    self.restart_engine_from_config();
                                                    let l = self.config.language;
                                                    self.show_toast(l.t(
                                                        "Device list refreshed",
                                                        "Daftar perangkat diperbarui",
                                                    ));
                                                }
                                                SettingsOutput::ThemeChanged => {
                                                    self.apply_active_theme(&ctx);
                                                    self.mark_dirty();
                                                }
                                                SettingsOutput::LanguageChanged => {
                                                    if let Some(ref mut tray) = self.tray {
                                                        tray.sync_language(self.config.language);
                                                    }
                                                    self.mark_dirty();
                                                    let l = self.config.language;
                                                    self.show_toast(l.t(
                                                        "Language: English",
                                                        "Bahasa: Indonesia",
                                                    ));
                                                }
                                                SettingsOutput::StartupToggled(enabled) => {
                                                    if let Err(e) = set_windows_startup_enabled(
                                                        enabled,
                                                        self.config.start_minimized,
                                                    ) {
                                                        self.show_toast(e);
                                                        self.settings_state.windows_startup =
                                                            !enabled;
                                                    } else {
                                                        let l = self.config.language;
                                                        self.show_toast(if enabled {
                                                            l.t(
                                                                "Rizuka will launch at Windows startup",
                                                                "Rizuka akan berjalan otomatis saat Windows menyala",
                                                            )
                                                        } else {
                                                            l.t(
                                                                "Auto-startup disabled",
                                                                "Startup otomatis dimatikan",
                                                            )
                                                        });
                                                    }
                                                }
                                                SettingsOutput::RestartWizard => {
                                                    self.inv.refresh_devices();
                                                    self.inv.refresh_apps();
                                                    self.wizard_state.step = 1;
                                                    self.screen = ScreenMode::Wizard;
                                                }
                                                SettingsOutput::TestOut2Preview => {
                                                    self.spawn_out2_preview_test(&ctx);
                                                }
                                                SettingsOutput::ConfigChanged => {
                                                    if self.settings_state.windows_startup {
                                                        let _ = set_windows_startup_enabled(
                                                            true,
                                                            self.config.start_minimized,
                                                        );
                                                    }
                                                    self.mark_dirty();
                                                }
                                            }
                                        }
                                    },
                                );
                            });
                        });
                }
            });

        if self.screen == ScreenMode::Mixer {
            self.render_popups(&ctx, pal);
        }
        self.render_toast(&ctx, pal);

        // Animasi meter (~21 Hz) dipicu oleh thread pengawas saat audio aktif;
        // di sini cukup jadwalkan ulang bila ada kilatan pad, toast, atau tes rekam berjalan.
        let now = Instant::now();
        let has_flash = self.pad_flash_until.values().any(|t| *t > now);
        let has_toast = self.toast_until.is_some_and(|t| t > now);
        if has_flash || has_toast || self.settings_state.preview_busy {
            ctx.request_repaint_after(Duration::from_millis(45));
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.watch_stop.store(true, Ordering::Relaxed);
        self.flush_config_now();
        if let Some(mut hk) = self.hk_service.take() {
            hk.stop();
        }
        if let Some(eng) = self.engine.take()
            && let Ok(mut guard) = eng.lock()
        {
            guard.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meter_noise_floor_and_repaint_gating_stop_when_steady() {
        assert_eq!(peak_to_led(0.0), 0);
        assert_eq!(peak_to_led(0.004), 0);
        assert!(peak_to_led(0.15) >= 4);
        assert_eq!(peak_to_led(1.0), 18);

        let mut last = [0u8; 4];
        let mut decay = 0u8;
        assert!(!should_repaint_meter([0, 0, 0, 0], &mut last, &mut decay));

        // Perubahan level memicu repaint lalu meluruh selama 6 frame hingga berhenti (0 FPS).
        assert!(should_repaint_meter([5, 0, 5, 5], &mut last, &mut decay));
        for _ in 0..6 {
            assert!(should_repaint_meter([5, 0, 5, 5], &mut last, &mut decay));
        }
        assert!(!should_repaint_meter([5, 0, 5, 5], &mut last, &mut decay));
    }
}
