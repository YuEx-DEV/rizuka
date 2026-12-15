use std::path::{Path, PathBuf};

use eframe::egui;
use global_hotkey::hotkey::HotKey;
use rizuka_engine::{
    AudioAppInfo, AudioDeviceInfo, BufferMode, EngineConfig, RizukaEngine, SoundboardTrigger,
    is_process_loopback_supported, list_audio_applications, list_capture_devices,
    list_render_devices, perceptual_pct_to_gain,
};
use rizuka_soundboard::{SoundPlayMode, ensure_builtin_wav_assets};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{PCWSTR, w};

use crate::config::{AppConfig, MicHotkeyMode, PadConfig, app_data_dir};
use crate::hotkey::HotkeyAction;

#[derive(Clone, Debug, Default)]
pub struct DeviceInventory {
    pub mics: Vec<AudioDeviceInfo>,
    pub outs: Vec<AudioDeviceInfo>,
    pub apps: Vec<AudioAppInfo>,
    pub loopback_supported: bool,
}

impl DeviceInventory {
    pub fn scan() -> Self {
        let mut inv = Self {
            loopback_supported: is_process_loopback_supported(),
            ..Default::default()
        };
        inv.refresh_devices();
        inv.refresh_apps();
        inv
    }

    pub fn refresh_devices(&mut self) {
        self.mics = list_capture_devices().unwrap_or_default();
        self.outs = list_render_devices().unwrap_or_default();
    }

    pub fn refresh_apps(&mut self) {
        self.apps = if self.loopback_supported {
            list_audio_applications().unwrap_or_default()
        } else {
            Vec::new()
        };
    }

    pub fn physical_outputs(&self) -> Vec<&AudioDeviceInfo> {
        self.outs.iter().filter(|d| !d.is_virtual_cable).collect()
    }

    pub fn virtual_cables(&self) -> Vec<&AudioDeviceInfo> {
        self.outs.iter().filter(|d| d.is_virtual_cable).collect()
    }

    pub fn has_virtual_cable(&self) -> bool {
        self.outs.iter().any(|d| d.is_virtual_cable)
    }
}

pub fn is_virtual_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("voicemod") || lower.contains("dummy") || lower.contains("cable")
}

pub fn pick_recommended_mic(mics: &[AudioDeviceInfo]) -> usize {
    mics.iter()
        .position(|d| !is_virtual_name(&d.name) && d.is_default)
        .or_else(|| mics.iter().position(|d| !is_virtual_name(&d.name)))
        .or_else(|| mics.iter().position(|d| d.is_default))
        .unwrap_or(0)
}

pub fn pick_recommended_headphone(outs: &[AudioDeviceInfo]) -> usize {
    outs.iter()
        .position(|d| !is_virtual_name(&d.name) && d.is_headphone && d.is_default)
        .or_else(|| {
            outs.iter()
                .position(|d| !is_virtual_name(&d.name) && d.is_headphone)
        })
        .or_else(|| {
            outs.iter()
                .position(|d| !is_virtual_name(&d.name) && d.is_default)
        })
        .unwrap_or(0)
}

/// Menentukan `EngineConfig` dari pengaturan tersimpan + fallback aman bila perangkat hilang.
pub fn build_engine_config(cfg: &AppConfig, inv: &DeviceInventory) -> EngineConfig {
    let mic = cfg
        .mic_device_id
        .as_deref()
        .and_then(|id| inv.mics.iter().find(|d| d.id == id))
        .or_else(|| (!inv.mics.is_empty()).then(|| &inv.mics[pick_recommended_mic(&inv.mics)]));

    let mon = cfg
        .monitor_device_id
        .as_deref()
        .and_then(|id| inv.outs.iter().find(|d| d.id == id))
        .or_else(|| {
            (!inv.outs.is_empty()).then(|| &inv.outs[pick_recommended_headphone(&inv.outs)])
        });

    let virt = cfg
        .virtual_device_id
        .as_deref()
        .and_then(|id| inv.outs.iter().find(|d| d.id == id))
        .or_else(|| inv.outs.iter().find(|d| d.is_virtual_cable));

    EngineConfig {
        mic_device_id: mic.map(|m| m.id.clone()),
        monitor_device_id: mon.map(|m| m.id.clone()),
        monitor_label: mon
            .map(|m| m.name.clone())
            .unwrap_or_else(|| "Monitor Standar".to_string()),
        virtual_device_id: virt.map(|v| v.id.clone()),
        virtual_label: virt
            .map(|v| v.name.clone())
            .unwrap_or_else(|| "Simulasi OUT 2 (VB-Cable belum terpasang)".to_string()),
        buffer_mode: BufferMode::from(cfg.buffer_mode),
        selected_app_exes: cfg.selected_app_exes.clone(),
    }
}

pub fn resolve_sounds_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        let beside_exe = exe_dir.join("assets").join("sounds");
        if beside_exe.exists() {
            return beside_exe;
        }
        if let Some(root) = exe_dir.parent().and_then(|p| p.parent()) {
            let repo_sounds = root.join("assets").join("sounds");
            if repo_sounds.parent().is_some_and(Path::exists) {
                return repo_sounds;
            }
        }
    }
    let cwd_sounds = PathBuf::from("assets").join("sounds");
    if cwd_sounds.parent().is_some_and(Path::exists) {
        return cwd_sounds;
    }
    app_data_dir().join("sounds")
}

/// Batas ukuran file di disk agar dimuat instan di RAM saat startup.
/// File lebih besar (seperti lagu penuh / mixtape WAV puluhan-ratusan MB) dimuat *on-demand*
/// ketika pad ditekan lalu otomatis dibebaskan dari RAM setelah selesai diputar.
pub const EAGER_PRELOAD_MAX_WAV_BYTES: u64 = 8 * 1024 * 1024;
pub const EAGER_PRELOAD_MAX_COMPRESSED_BYTES: u64 = 1_500_000;
/// Batas ukuran PCM terdekode (`8 MB` ≈ 43 detik stereo 48 kHz 16-bit) untuk auto-evict saat idle.
pub const EAGER_MAX_DECODED_BYTES: usize = 8 * 1024 * 1024;

pub fn should_defer_sound_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    let is_wav = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("wav"));
    let limit = if is_wav {
        EAGER_PRELOAD_MAX_WAV_BYTES
    } else {
        EAGER_PRELOAD_MAX_COMPRESSED_BYTES
    };
    meta.len() > limit
}

/// Memuat seluruh pad soundboard bawaan & file tambahan pengguna lewat [`SoundboardTrigger`]
/// (dapat dijalankan secara asinkron di thread latar tanpa memblokir boot UI).
pub fn sync_pads_via_trigger(trigger: &SoundboardTrigger, pads: &[PadConfig], sounds_dir: &Path) {
    let _ = ensure_builtin_wav_assets(sounds_dir);
    for pad in pads {
        let gain = perceptual_pct_to_gain(pad.volume_pct);
        let mode = SoundPlayMode::from(pad.mode);
        let target_path = if let Some(ref custom) = pad.file_path {
            PathBuf::from(custom)
        } else if let Some(ref builtin) = pad.builtin_file {
            sounds_dir.join(builtin)
        } else {
            continue;
        };
        if should_defer_sound_file(&target_path) {
            trigger.register_deferred_file(pad.slot_id, target_path, gain, mode);
        } else {
            let _ = trigger.load_file(pad.slot_id, &target_path, gain, mode);
        }
    }
}

/// Memuat seluruh pad soundboard bawaan & file tambahan pengguna ke dalam mesin audio.
pub fn sync_pads_into_engine(engine: &RizukaEngine, pads: &[PadConfig], sounds_dir: &Path) {
    sync_pads_via_trigger(&engine.soundboard_trigger(), pads, sounds_dir);
}

pub fn build_hotkey_bindings(
    pads: &[PadConfig],
    stop_all_hk: &str,
    mic_mode: MicHotkeyMode,
    mic_hk: &str,
) -> Vec<(HotKey, HotkeyAction)> {
    let mut list = Vec::new();
    for pad in pads {
        let hk_str = pad.hotkey.trim();
        if !hk_str.is_empty()
            && let Ok(hk) = hk_str.parse::<HotKey>()
        {
            list.push((hk, HotkeyAction::TriggerPad(pad.slot_id)));
        }
    }
    let stop_str = stop_all_hk.trim();
    if !stop_str.is_empty()
        && let Ok(hk) = stop_str.parse::<HotKey>()
    {
        list.push((hk, HotkeyAction::StopAllSounds));
    }
    if mic_mode != MicHotkeyMode::Normal {
        let mic_str = mic_hk.trim();
        if !mic_str.is_empty()
            && let Ok(hk) = mic_str.parse::<HotKey>()
        {
            list.push((hk, HotkeyAction::MicHoldKey));
        }
    }
    list
}

/// Menangkap kombinasi tombol yang ditekan user di `egui` lalu mengubahnya jadi string valid `HotKey`.
/// Mengembalikan `Some(None)` bila user menekan `Esc` (batal), `Some(Some(""))` bila `Backspace` (hapus).
pub fn capture_egui_hotkey(ctx: &egui::Context) -> Option<Option<String>> {
    ctx.input(|i| {
        if i.key_pressed(egui::Key::Escape) {
            return Some(None);
        }
        if i.key_pressed(egui::Key::Backspace) {
            return Some(Some(String::new()));
        }
        for ev in &i.events {
            if let egui::Event::Key {
                key,
                pressed: true,
                repeat: false,
                modifiers,
                ..
            } = ev
                && let Some(key_name) = egui_key_to_hotkey_token(*key)
            {
                let mut parts = Vec::new();
                if modifiers.ctrl {
                    parts.push("Ctrl");
                }
                if modifiers.alt {
                    parts.push("Alt");
                }
                if modifiers.shift {
                    parts.push("Shift");
                }
                parts.push(key_name);
                let combo = parts.join("+");
                if combo.parse::<HotKey>().is_ok() {
                    return Some(Some(combo));
                }
            }
        }
        None
    })
}

fn egui_key_to_hotkey_token(k: egui::Key) -> Option<&'static str> {
    use egui::Key::*;
    Some(match k {
        F1 => "F1",
        F2 => "F2",
        F3 => "F3",
        F4 => "F4",
        F5 => "F5",
        F6 => "F6",
        F7 => "F7",
        F8 => "F8",
        F9 => "F9",
        F10 => "F10",
        F11 => "F11",
        F12 => "F12",
        F13 => "F13",
        F14 => "F14",
        F15 => "F15",
        F16 => "F16",
        F17 => "F17",
        F18 => "F18",
        F19 => "F19",
        F20 => "F20",
        A => "A",
        B => "B",
        C => "C",
        D => "D",
        E => "E",
        F => "F",
        G => "G",
        H => "H",
        I => "I",
        J => "J",
        K => "K",
        L => "L",
        M => "M",
        N => "N",
        O => "O",
        P => "P",
        Q => "Q",
        R => "R",
        S => "S",
        T => "T",
        U => "U",
        V => "V",
        W => "W",
        X => "X",
        Y => "Y",
        Z => "Z",
        Num0 => "0",
        Num1 => "1",
        Num2 => "2",
        Num3 => "3",
        Num4 => "4",
        Num5 => "5",
        Num6 => "6",
        Num7 => "7",
        Num8 => "8",
        Num9 => "9",
        Space => "Space",
        Insert => "Insert",
        Delete => "Delete",
        Home => "Home",
        End => "End",
        PageUp => "PageUp",
        PageDown => "PageDown",
        Minus => "Minus",
        Equals => "Equal",
        OpenBracket => "[",
        CloseBracket => "]",
        Comma => ",",
        Period => ".",
        Slash => "/",
        Backslash => "\\",
        Backtick => "`",
        Semicolon => ";",
        Quote => "'",
        ArrowUp => "Up",
        ArrowDown => "Down",
        ArrowLeft => "Left",
        ArrowRight => "Right",
        _ => return None,
    })
}

pub fn open_folder_in_explorer(path: &Path) {
    let wide: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let _ = ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(wide.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        );
    }
}

pub fn is_supported_audio_ext(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|s| matches!(s.to_ascii_lowercase().as_str(), "wav" | "mp3" | "ogg" | "flac"))
        .unwrap_or(false)
}
