use std::fs;
use std::path::{Path, PathBuf};

use rizuka_engine::{
    BufferMode, MIC_MAX_VOLUME_PCT, MixerParams, NoiseCancelMode, VoicePreset,
};
use rizuka_soundboard::{BUILTIN_SOUNDS, MAX_SOUNDBOARD_SLOTS, SoundPlayMode};
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ,
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegGetValueW, RegOpenKeyExW, RegSetValueExW,
};
use windows::core::w;

#[derive(Copy, Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    #[default]
    En,
    Id,
}

impl Language {
    pub const ALL: [Self; 2] = [Self::En, Self::Id];

    pub fn label(self) -> &'static str {
        match self {
            Language::En => "English",
            Language::Id => "Bahasa Indonesia",
        }
    }

    #[inline]
    pub fn t<'a>(self, en: &'a str, id: &'a str) -> &'a str {
        match self {
            Language::En => en,
            Language::Id => id,
        }
    }

    pub fn voice_name(self, vp: VoicePreset) -> &'static str {
        match (self, vp) {
            (_, VoicePreset::Normal) => "Normal",
            (_, VoicePreset::Chipmunk) => "Chipmunk",
            (Language::En, VoicePreset::Berat) => "Deep",
            (Language::Id, VoicePreset::Berat) => "Berat",
            (_, VoicePreset::Robot) => "Robot",
            (_, VoicePreset::Radio) => "Radio",
            (_, VoicePreset::Echo) => "Echo",
            (Language::En, VoicePreset::Gua) => "Cave",
            (Language::Id, VoicePreset::Gua) => "Gua",
            (Language::En, VoicePreset::Distorsi) => "Distortion",
            (Language::Id, VoicePreset::Distorsi) => "Distorsi",
        }
    }

    pub fn pad_mode_name(self, m: SoundPlayMode) -> &'static str {
        match (self, m) {
            (Language::En, SoundPlayMode::StopIfPlaying) => "Stop when pressed again",
            (Language::Id, SoundPlayMode::StopIfPlaying) => "Stop kalau ditekan lagi",
            (Language::En, SoundPlayMode::Overlap) => "Overlap",
            (Language::Id, SoundPlayMode::Overlap) => "Tumpuk",
            (_, SoundPlayMode::Loop) => "Loop",
        }
    }

    pub fn mic_mode_name(self, m: MicHotkeyMode) -> &'static str {
        match (self, m) {
            (Language::En, MicHotkeyMode::Normal) => "Normal (always active)",
            (Language::Id, MicHotkeyMode::Normal) => "Normal (selalu aktif)",
            (Language::En, MicHotkeyMode::PushToTalk) => "Push-to-Talk (hold to talk)",
            (Language::Id, MicHotkeyMode::PushToTalk) => "Push-to-Talk (tahan untuk bicara)",
            (Language::En, MicHotkeyMode::PushToMute) => "Push-to-Mute (hold to mute)",
            (Language::Id, MicHotkeyMode::PushToMute) => "Push-to-Mute (tahan untuk bisu)",
        }
    }

    pub fn theme_name(self, t: ThemePreference) -> &'static str {
        match (self, t) {
            (Language::En, ThemePreference::System) => "Follow Windows",
            (Language::Id, ThemePreference::System) => "Ikuti Windows",
            (Language::En, ThemePreference::Light) => "Light",
            (Language::Id, ThemePreference::Light) => "Terang",
            (Language::En, ThemePreference::Dark) => "Dark",
            (Language::Id, ThemePreference::Dark) => "Gelap",
        }
    }

    pub fn chat_echo_warning(self) -> &'static str {
        self.t(
            "This may cause friends to hear their own echo.",
            "Ini bisa bikin temanmu dengar suaranya sendiri (echo).",
        )
    }

    pub fn noise_cancel_name(self, mode: NoiseCancelMode) -> &'static str {
        match (self, mode) {
            (Language::En, NoiseCancelMode::None) => "Off",
            (Language::Id, NoiseCancelMode::None) => "Mati",
            (Language::En, NoiseCancelMode::Low) => "Low",
            (Language::Id, NoiseCancelMode::Low) => "Rendah",
            (Language::En, NoiseCancelMode::Mid) => "Mid",
            (Language::Id, NoiseCancelMode::Mid) => "Sedang",
            (Language::En, NoiseCancelMode::High) => "High",
            (Language::Id, NoiseCancelMode::High) => "Tinggi",
        }
    }
}

#[derive(Copy, Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoiseCancelSetting {
    None,
    Low,
    #[default]
    Mid,
    High,
}

impl From<NoiseCancelMode> for NoiseCancelSetting {
    fn from(m: NoiseCancelMode) -> Self {
        match m {
            NoiseCancelMode::None => Self::None,
            NoiseCancelMode::Low => Self::Low,
            NoiseCancelMode::Mid => Self::Mid,
            NoiseCancelMode::High => Self::High,
        }
    }
}

impl From<NoiseCancelSetting> for NoiseCancelMode {
    fn from(s: NoiseCancelSetting) -> Self {
        match s {
            NoiseCancelSetting::None => Self::None,
            NoiseCancelSetting::Low => Self::Low,
            NoiseCancelSetting::Mid => Self::Mid,
            NoiseCancelSetting::High => Self::High,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemePreference {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Copy, Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BufferModeSetting {
    LowLatency,
    #[default]
    Balanced,
    PotatoSafe,
}

impl From<BufferMode> for BufferModeSetting {
    fn from(m: BufferMode) -> Self {
        match m {
            BufferMode::LowLatency => Self::LowLatency,
            BufferMode::Balanced => Self::Balanced,
            BufferMode::PotatoSafe => Self::PotatoSafe,
        }
    }
}

impl From<BufferModeSetting> for BufferMode {
    fn from(s: BufferModeSetting) -> Self {
        match s {
            BufferModeSetting::LowLatency => Self::LowLatency,
            BufferModeSetting::Balanced => Self::Balanced,
            BufferModeSetting::PotatoSafe => Self::PotatoSafe,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MicHotkeyMode {
    #[default]
    Normal,
    PushToTalk,
    PushToMute,
}

impl MicHotkeyMode {
    pub const ALL: [Self; 3] = [Self::Normal, Self::PushToTalk, Self::PushToMute];

    pub fn as_u8(self) -> u8 {
        match self {
            Self::Normal => 0,
            Self::PushToTalk => 1,
            Self::PushToMute => 2,
        }
    }

    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::PushToTalk,
            2 => Self::PushToMute,
            _ => Self::Normal,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PadModeSetting {
    #[default]
    StopIfPlaying,
    Overlap,
    Loop,
}

impl From<SoundPlayMode> for PadModeSetting {
    fn from(m: SoundPlayMode) -> Self {
        match m {
            SoundPlayMode::StopIfPlaying => Self::StopIfPlaying,
            SoundPlayMode::Overlap => Self::Overlap,
            SoundPlayMode::Loop => Self::Loop,
        }
    }
}

impl From<PadModeSetting> for SoundPlayMode {
    fn from(s: PadModeSetting) -> Self {
        match s {
            PadModeSetting::StopIfPlaying => Self::StopIfPlaying,
            PadModeSetting::Overlap => Self::Overlap,
            PadModeSetting::Loop => Self::Loop,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PadConfig {
    pub slot_id: u32,
    pub name: String,
    #[serde(default)]
    pub builtin_file: Option<String>,
    #[serde(default)]
    pub file_path: Option<String>,
    #[serde(default)]
    pub hotkey: String,
    #[serde(default = "default_pad_vol")]
    pub volume_pct: u8,
    #[serde(default)]
    pub mode: PadModeSetting,
}

fn default_pad_vol() -> u8 {
    100
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub wizard_completed: bool,
    pub mic_device_id: Option<String>,
    pub monitor_device_id: Option<String>,
    pub virtual_device_id: Option<String>,
    pub buffer_mode: BufferModeSetting,
    pub selected_app_exes: Vec<String>,

    pub mic_volume_pct: u8,
    pub mic_muted: bool,
    pub noise_cancel_mode: NoiseCancelSetting,
    #[serde(rename = "mic_clean_enabled", default, skip_serializing)]
    legacy_mic_clean_enabled: Option<bool>,
    pub voice_preset: u8,

    pub app_volume_pct: u8,
    pub app_muted: bool,

    pub monitor_volume_pct: u8,
    pub monitor_muted: bool,
    pub hear_me: bool,
    pub hear_soundboard: bool,

    pub virtual_volume_pct: u8,
    pub virtual_muted: bool,

    pub soundboard_volume_pct: u8,
    pub stop_all_hotkey: String,
    pub pads: Vec<PadConfig>,

    pub mic_hotkey_mode: MicHotkeyMode,
    pub mic_hotkey: String,

    pub theme: ThemePreference,
    #[serde(default)]
    pub language: Language,
    pub start_minimized: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            wizard_completed: false,
            mic_device_id: None,
            monitor_device_id: None,
            virtual_device_id: None,
            buffer_mode: BufferModeSetting::Balanced,
            selected_app_exes: Vec::new(),

            mic_volume_pct: 80,
            mic_muted: false,
            noise_cancel_mode: NoiseCancelSetting::Mid,
            legacy_mic_clean_enabled: None,
            voice_preset: VoicePreset::Normal.as_u8(),

            app_volume_pct: 80,
            app_muted: false,

            monitor_volume_pct: 100,
            monitor_muted: false,
            hear_me: false,
            hear_soundboard: true,

            virtual_volume_pct: 100,
            virtual_muted: false,

            soundboard_volume_pct: 75,
            stop_all_hotkey: String::from("F7"),
            pads: default_builtin_pads(),

            mic_hotkey_mode: MicHotkeyMode::Normal,
            mic_hotkey: String::from("F8"),

            theme: ThemePreference::System,
            language: Language::En,
            start_minimized: false,
        }
    }
}

pub fn default_builtin_pads() -> Vec<PadConfig> {
    BUILTIN_SOUNDS
        .iter()
        .enumerate()
        .map(|(i, spec)| PadConfig {
            slot_id: i as u32,
            name: spec.pad_name.to_string(),
            builtin_file: Some(spec.file_name.to_string()),
            file_path: None,
            hotkey: spec.default_hotkey.to_string(),
            volume_pct: 100,
            mode: PadModeSetting::from(spec.default_mode),
        })
        .collect()
}

pub fn app_data_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Rizuka")
}

pub fn config_file_path() -> PathBuf {
    app_data_dir().join("config.toml")
}

impl AppConfig {
    pub fn load_or_default() -> Self {
        let path = config_file_path();
        Self::load_from_path(&path)
    }

    pub fn load_from_path(path: &Path) -> Self {
        match fs::read_to_string(path) {
            Ok(raw) => {
                let mut cfg = toml::from_str::<AppConfig>(&raw).unwrap_or_default();
                if !raw.contains("noise_cancel_mode")
                    && let Some(legacy_on) = cfg.legacy_mic_clean_enabled
                {
                    cfg.noise_cancel_mode = if legacy_on {
                        NoiseCancelSetting::Mid
                    } else {
                        NoiseCancelSetting::None
                    };
                }
                cfg.legacy_mic_clean_enabled = None;
                cfg
            }
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) -> Result<(), String> {
        self.save_to_path(&config_file_path())
    }

    pub fn save_to_path(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Gagal membuat folder konfigurasi: {e}"))?;
        }
        let encoded =
            toml::to_string_pretty(self).map_err(|e| format!("Gagal membuat TOML: {e}"))?;
        fs::write(path, encoded).map_err(|e| format!("Gagal menulis {}: {e}", path.display()))
    }

    /// Menerapkan parameter volume, toggle, efek, dan mute ke [`MixerParams`].
    pub fn apply_to_params(&self, params: &MixerParams, ptt_held: bool) {
        use std::sync::atomic::Ordering;

        params
            .mic_volume_pct
            .store(self.mic_volume_pct.min(MIC_MAX_VOLUME_PCT), Ordering::Relaxed);
        let eff_mic_mute = match self.mic_hotkey_mode {
            MicHotkeyMode::Normal => self.mic_muted,
            MicHotkeyMode::PushToTalk => self.mic_muted || !ptt_held,
            MicHotkeyMode::PushToMute => self.mic_muted || ptt_held,
        };
        params.mic_muted.store(eff_mic_mute, Ordering::Relaxed);
        params.set_noise_cancel_mode(NoiseCancelMode::from(self.noise_cancel_mode));
        params.set_voice_preset(VoicePreset::from_u8(self.voice_preset));

        params
            .app_volume_pct
            .store(self.app_volume_pct.min(100), Ordering::Relaxed);
        params.app_muted.store(self.app_muted, Ordering::Relaxed);

        params
            .monitor_volume_pct
            .store(self.monitor_volume_pct.min(100), Ordering::Relaxed);
        params
            .monitor_muted
            .store(self.monitor_muted, Ordering::Relaxed);
        params.hear_me.store(self.hear_me, Ordering::Relaxed);
        params
            .hear_soundboard
            .store(self.hear_soundboard, Ordering::Relaxed);

        params
            .virtual_volume_pct
            .store(self.virtual_volume_pct.min(100), Ordering::Relaxed);
        params
            .virtual_muted
            .store(self.virtual_muted, Ordering::Relaxed);

        params
            .soundboard_volume_pct
            .store(self.soundboard_volume_pct.min(100), Ordering::Relaxed);
    }

    /// Menyalin nilai terkini dari [`MixerParams`] kembali ke struct ini (kecuali efektivitas PTT).
    pub fn sync_from_params(&mut self, params: &MixerParams) {
        use std::sync::atomic::Ordering;

        self.mic_volume_pct = params.mic_volume_pct.load(Ordering::Relaxed);
        if self.mic_hotkey_mode == MicHotkeyMode::Normal {
            self.mic_muted = params.mic_muted.load(Ordering::Relaxed);
        }
        self.noise_cancel_mode = NoiseCancelSetting::from(params.noise_cancel_mode());
        self.voice_preset = params.voice_preset().as_u8();

        self.app_volume_pct = params.app_volume_pct.load(Ordering::Relaxed);
        self.app_muted = params.app_muted.load(Ordering::Relaxed);

        self.monitor_volume_pct = params.monitor_volume_pct.load(Ordering::Relaxed);
        self.monitor_muted = params.monitor_muted.load(Ordering::Relaxed);
        self.hear_me = params.hear_me.load(Ordering::Relaxed);
        self.hear_soundboard = params.hear_soundboard.load(Ordering::Relaxed);

        self.virtual_volume_pct = params.virtual_volume_pct.load(Ordering::Relaxed);
        self.virtual_muted = params.virtual_muted.load(Ordering::Relaxed);

        self.soundboard_volume_pct = params.soundboard_volume_pct.load(Ordering::Relaxed);
    }

    /// Mencari `slot_id` kosong terkecil (`0..MAX_SOUNDBOARD_SLOTS`) agar ID bekas hapus dipakai ulang.
    pub fn next_pad_slot_id(&self) -> Option<u32> {
        (0..MAX_SOUNDBOARD_SLOTS as u32)
            .find(|&id| !self.pads.iter().any(|p| p.slot_id == id))
    }
}

pub fn is_windows_startup_enabled() -> bool {
    let mut buf = [0u16; 512];
    let mut byte_len = (buf.len() * 2) as u32;
    let err = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Run"),
            w!("Rizuka"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut byte_len),
        )
    };
    err == ERROR_SUCCESS && byte_len > 2
}

pub fn set_windows_startup_enabled(enabled: bool, start_minimized: bool) -> Result<(), String> {
    if enabled {
        let exe = std::env::current_exe()
            .map_err(|e| format!("Gagal membaca lokasi Rizuka.exe: {e}"))?;
        let cmd = if start_minimized {
            format!("\"{}\" --minimized", exe.display())
        } else {
            format!("\"{}\"", exe.display())
        };
        let mut wide: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = unsafe {
            std::slice::from_raw_parts(wide.as_mut_ptr().cast::<u8>(), wide.len() * 2)
        };

        let mut hkey = HKEY::default();
        let err = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                w!(r"Software\Microsoft\Windows\CurrentVersion\Run"),
                Some(0),
                None,
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut hkey,
                None,
            )
        };
        if err != ERROR_SUCCESS {
            return Err(format!("Gagal membuka Registry Startup ({:?})", err));
        }

        let set_err = unsafe { RegSetValueExW(hkey, w!("Rizuka"), Some(0), REG_SZ, Some(bytes)) };
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        if set_err != ERROR_SUCCESS {
            return Err(format!("Gagal menulis Registry Startup ({:?})", set_err));
        }
        Ok(())
    } else {
        let mut hkey = HKEY::default();
        let err = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                w!(r"Software\Microsoft\Windows\CurrentVersion\Run"),
                Some(0),
                KEY_SET_VALUE,
                &mut hkey,
            )
        };
        if err != ERROR_SUCCESS {
            return Ok(());
        }
        let _ = unsafe { RegDeleteValueW(hkey, w!("Rizuka")) };
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toml_roundtrip_preserves_all_fields() {
        let cfg = AppConfig {
            wizard_completed: true,
            mic_device_id: Some("mic-123".to_string()),
            monitor_device_id: Some("mon-456".to_string()),
            buffer_mode: BufferModeSetting::PotatoSafe,
            selected_app_exes: vec!["Spotify.exe".to_string()],
            voice_preset: 3,
            noise_cancel_mode: NoiseCancelSetting::High,
            mic_hotkey_mode: MicHotkeyMode::PushToTalk,
            mic_hotkey: "F8".to_string(),
            theme: ThemePreference::Dark,
            language: Language::Id,
            ..Default::default()
        };

        let dir = std::env::temp_dir().join("rizuka_test_config");
        let path = dir.join("config.toml");
        cfg.save_to_path(&path).unwrap();
        let loaded = AppConfig::load_from_path(&path);
        let _ = fs::remove_dir_all(&dir);

        assert_eq!(loaded, cfg);
    }

    #[test]
    fn next_pad_slot_id_reuses_deleted_slot() {
        let mut cfg = AppConfig::default();
        cfg.pads.retain(|p| p.slot_id != 2);
        assert_eq!(cfg.next_pad_slot_id(), Some(2));
    }

    #[test]
    fn default_language_is_english_and_legacy_toml_defaults_to_english() {
        assert_eq!(AppConfig::default().language, Language::En);
        let cfg = AppConfig::default();
        let toml_without_lang: String = toml::to_string_pretty(&cfg)
            .unwrap()
            .lines()
            .filter(|l| !l.trim_start().starts_with("language"))
            .collect::<Vec<_>>()
            .join("\n");
        let parsed: AppConfig = toml::from_str(&toml_without_lang).unwrap();
        assert_eq!(parsed.language, Language::En);
    }

    #[test]
    fn legacy_mic_clean_enabled_migrates_to_noise_cancel_mode() {
        let dir = std::env::temp_dir().join("rizuka_test_legacy_nc");
        let _ = fs::create_dir_all(&dir);
        let p_off = dir.join("off.toml");
        let p_on = dir.join("on.toml");
        fs::write(&p_off, "mic_clean_enabled = false\n").unwrap();
        fs::write(&p_on, "mic_clean_enabled = true\n").unwrap();

        assert_eq!(
            AppConfig::load_from_path(&p_off).noise_cancel_mode,
            NoiseCancelSetting::None
        );
        assert_eq!(
            AppConfig::load_from_path(&p_on).noise_cancel_mode,
            NoiseCancelSetting::Mid
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
