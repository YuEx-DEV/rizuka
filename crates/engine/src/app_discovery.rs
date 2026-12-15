use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use wasapi::{DeviceEnumerator, DeviceState, Direction, SessionState};
use windows::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::System::Threading::{
    GetExitCodeProcess, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::core::{PWSTR, w};

use crate::device::ensure_com_mta;
use crate::error::EngineError;

/// Build number minimum Windows 10 versi 2004 yang mendukung Process Loopback API.
pub const MIN_PROCESS_LOOPBACK_BUILD: u32 = 19041;

/// Informasi aplikasi yang memiliki sesi audio di Windows.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioAppInfo {
    /// Nama berkas `.exe` (contoh: `"Spotify.exe"`, `"chrome.exe"`).
    pub exe_name: String,
    /// Nama ramah untuk ditampilkan ke pengguna (contoh: `"Spotify"`, `"Chrome"`).
    pub display_name: String,
    /// Benar jika aplikasi sedang mengeluarkan suara (`SessionState::Active`).
    pub is_playing: bool,
    /// Puncak suara sesi saat dipindai (`0.0..=1.0`).
    pub peak: f32,
    /// Benar jika aplikasi merupakan aplikasi obrolan suara (berisiko echo).
    pub is_chat_app: bool,
}

/// Membaca nomor build Windows dari Registry (tidak terpengaruh manifest).
pub fn windows_build_number() -> u32 {
    let mut buf = [0u16; 32];
    let mut byte_len = (buf.len() * 2) as u32;
    let err = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"),
            w!("CurrentBuildNumber"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut byte_len),
        )
    };
    if err.0 == 0 && byte_len >= 2 {
        let char_len = (byte_len as usize / 2).saturating_sub(1);
        if let Ok(s) = String::from_utf16(&buf[..char_len])
            && let Ok(num) = s.trim().parse::<u32>()
        {
            return num;
        }
    }
    0
}

/// Mengecek apakah Windows mendukung Process Loopback API (Windows 10 versi 2004 / build 19041+).
pub fn is_process_loopback_supported() -> bool {
    windows_build_number() >= MIN_PROCESS_LOOPBACK_BUILD
}

/// Mengecek apakah nama `.exe` merupakan aplikasi obrolan (Discord, Zoom, Teams, WhatsApp)
/// yang berisiko menimbulkan gema (echo) bila dikirim balik ke mic virtual.
pub fn is_chat_app_exe(exe_name: &str) -> bool {
    let lower = exe_name.to_ascii_lowercase();
    lower.contains("discord")
        || lower.contains("zoom")
        || lower.contains("teams")
        || lower.contains("whatsapp")
}

/// Pesan peringatan saat pengguna memilih aplikasi obrolan di IN 2.
pub const CHAT_APP_ECHO_WARNING: &str =
    "Ini bisa bikin temanmu dengar suaranya sendiri (echo)";

/// Mengubah nama `.exe` menjadi nama tampilan yang rapi.
pub fn friendly_app_name(exe_name: &str) -> String {
    let stem = Path::new(exe_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(exe_name);
    match stem.to_ascii_lowercase().as_str() {
        "chrome" => "Google Chrome".to_string(),
        "msedge" => "Microsoft Edge".to_string(),
        "firefox" => "Firefox".to_string(),
        "brave" => "Brave".to_string(),
        "opera" => "Opera".to_string(),
        "spotify" => "Spotify".to_string(),
        "vlc" => "VLC".to_string(),
        "discord" | "discordptb" | "discordcanary" => "Discord".to_string(),
        "zoom" | "zoomworkspace" => "Zoom".to_string(),
        "ms-teams" | "teams" => "Microsoft Teams".to_string(),
        "whatsapp" => "WhatsApp".to_string(),
        _ => {
            let mut chars = stem.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => exe_name.to_string(),
            }
        }
    }
}

/// Mengecek apakah proses masih hidup di Windows.
pub fn is_process_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    let Ok(handle) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) })
    else {
        return false;
    };
    let mut exit_code = 0u32;
    let ok = unsafe { GetExitCodeProcess(handle, &mut exit_code) }.is_ok();
    let _ = unsafe { CloseHandle(handle) };
    ok && exit_code == STILL_ACTIVE.0 as u32
}

/// Daftar aplikasi yang sedang memiliki sesi audio di Windows (mengecualikan Rizuka sendiri).
pub fn list_audio_applications() -> Result<Vec<AudioAppInfo>, EngineError> {
    ensure_com_mta();
    let self_pid = std::process::id();
    let proc_table = snapshot_processes();
    let enumerator = DeviceEnumerator::new()?;
    let collection = enumerator.get_device_collection(Direction::Render)?;

    // Kelompokkan per nama exe huruf kecil agar aplikasi multi-proses (Chrome, Spotify, dll.)
    // tampil sekali saja sebagai satu entri ramah pengguna.
    let mut grouped: BTreeMap<String, AudioAppInfo> = BTreeMap::new();

    for item in &collection {
        let Ok(dev) = item else { continue };
        if dev.get_state().ok() != Some(DeviceState::Active) {
            continue;
        }
        let Ok(manager) = dev.get_iaudiosessionmanager() else {
            continue;
        };
        let Ok(sessions) = manager.get_audiosessionenumerator() else {
            continue;
        };

        for session_res in &sessions {
            let Ok(control) = session_res else { continue };
            let Ok(state) = control.get_state() else {
                continue;
            };
            if state == SessionState::Expired {
                continue;
            }
            let Ok(pid) = control.get_process_id() else {
                continue;
            };
            if pid == 0 || pid == self_pid {
                continue;
            }

            let exe_name = proc_table
                .get(&pid)
                .map(|p| p.exe_name.clone())
                .or_else(|| query_process_exe_name(pid))
                .unwrap_or_default();

            if exe_name.is_empty() || is_rizuka_exe(&exe_name) {
                continue;
            }

            let peak = control
                .get_audiometerinformation()
                .and_then(|m| m.get_peak_value())
                .unwrap_or(0.0);
            let is_playing = state == SessionState::Active || peak > 0.0005;

            let key = exe_name.to_ascii_lowercase();
            let entry = grouped.entry(key).or_insert_with(|| AudioAppInfo {
                display_name: friendly_app_name(&exe_name),
                is_chat_app: is_chat_app_exe(&exe_name),
                exe_name,
                is_playing: false,
                peak: 0.0,
            });
            entry.is_playing |= is_playing;
            if peak > entry.peak {
                entry.peak = peak;
            }
        }
    }

    let mut apps: Vec<AudioAppInfo> = grouped.into_values().collect();
    apps.sort_by(|a, b| {
        b.is_playing
            .cmp(&a.is_playing)
            .then_with(|| a.display_name.to_ascii_lowercase().cmp(&b.display_name.to_ascii_lowercase()))
    });
    Ok(apps)
}

/// Menemukan PID induk (root process tree) untuk setiap nama `.exe` yang dipilih user.
/// Dengan melampirkan Process Loopback `include_tree = true` ke root PID, seluruh
/// sub-proses (tab browser baru / audio service) otomatis ikut tertangkap.
pub fn find_target_root_pids(selected_exes: &[String]) -> Vec<(String, u32)> {
    if selected_exes.is_empty() {
        return Vec::new();
    }

    let wanted: BTreeSet<String> = selected_exes
        .iter()
        .map(|s| s.to_ascii_lowercase())
        .collect();
    let self_pid = std::process::id();
    let proc_table = snapshot_processes();

    let mut targets: BTreeSet<(String, u32)> = BTreeSet::new();

    for (&pid, info) in &proc_table {
        if pid == 0 || pid == self_pid {
            continue;
        }
        let exe_lower = info.exe_name.to_ascii_lowercase();
        if is_rizuka_exe(&exe_lower) || !wanted.contains(&exe_lower) {
            continue;
        }
        let root_pid = resolve_same_exe_root_pid(pid, &exe_lower, &proc_table);
        targets.insert((exe_lower, root_pid));
    }

    targets.into_iter().collect()
}

/// Memanjat silsilah parent proses selama induknya memiliki nama `.exe` yang sama.
fn resolve_same_exe_root_pid(
    start_pid: u32,
    exe_lower: &str,
    table: &HashMap<u32, ProcEntry>,
) -> u32 {
    let mut current = start_pid;
    for _ in 0..32 {
        let Some(entry) = table.get(&current) else {
            break;
        };
        let parent = entry.parent_pid;
        if parent == 0 || parent == current {
            break;
        }
        if let Some(p_entry) = table.get(&parent)
            && p_entry.exe_name.eq_ignore_ascii_case(exe_lower)
        {
            current = parent;
            continue;
        }
        break;
    }
    current
}

#[derive(Clone, Debug)]
struct ProcEntry {
    parent_pid: u32,
    exe_name: String,
}

fn snapshot_processes() -> HashMap<u32, ProcEntry> {
    let mut map = HashMap::new();
    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return map;
    };

    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };

    if unsafe { Process32FirstW(snapshot, &mut entry) }.is_ok() {
        loop {
            let len = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            let exe_name = String::from_utf16_lossy(&entry.szExeFile[..len]);
            if entry.th32ProcessID != 0 && !exe_name.is_empty() {
                map.insert(
                    entry.th32ProcessID,
                    ProcEntry {
                        parent_pid: entry.th32ParentProcessID,
                        exe_name,
                    },
                );
            }
            if unsafe { Process32NextW(snapshot, &mut entry) }.is_err() {
                break;
            }
        }
    }

    let _ = unsafe { CloseHandle(snapshot) };
    map
}

fn query_process_exe_name(pid: u32) -> Option<String> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buf = [0u16; 512];
    let mut size = buf.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut size,
        )
    }
    .is_ok();
    let _ = unsafe { CloseHandle(handle) };
    if !ok || size == 0 {
        return None;
    }
    let full = String::from_utf16_lossy(&buf[..size as usize]);
    Path::new(&full)
        .file_name()
        .and_then(|s| s.to_str())
        .map(str::to_string)
}

#[inline]
fn is_rizuka_exe(exe_name: &str) -> bool {
    exe_name.eq_ignore_ascii_case("rizuka.exe")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_app_detection_matches_supported_apps() {
        assert!(is_chat_app_exe("Discord.exe"));
        assert!(is_chat_app_exe("DiscordCanary.exe"));
        assert!(is_chat_app_exe("Zoom.exe"));
        assert!(is_chat_app_exe("ms-teams.exe"));
        assert!(is_chat_app_exe("WhatsApp.exe"));

        assert!(!is_chat_app_exe("Spotify.exe"));
        assert!(!is_chat_app_exe("chrome.exe"));
    }

    #[test]
    fn resolves_root_pid_within_same_exe_tree() {
        let mut table = HashMap::new();
        table.insert(
            100,
            ProcEntry {
                parent_pid: 1,
                exe_name: "explorer.exe".into(),
            },
        );
        table.insert(
            200,
            ProcEntry {
                parent_pid: 100,
                exe_name: "chrome.exe".into(),
            },
        );
        table.insert(
            205,
            ProcEntry {
                parent_pid: 200,
                exe_name: "chrome.exe".into(),
            },
        );
        table.insert(
            210,
            ProcEntry {
                parent_pid: 205,
                exe_name: "chrome.exe".into(),
            },
        );

        assert_eq!(resolve_same_exe_root_pid(210, "chrome.exe", &table), 200);
        assert_eq!(resolve_same_exe_root_pid(200, "chrome.exe", &table), 200);
    }

    #[test]
    fn friendly_names_format_cleanly() {
        assert_eq!(friendly_app_name("chrome.exe"), "Google Chrome");
        assert_eq!(friendly_app_name("Spotify.exe"), "Spotify");
        assert_eq!(friendly_app_name("vlc.exe"), "VLC");
        assert_eq!(friendly_app_name("notepad.exe"), "Notepad");
    }

    #[test]
    fn current_windows_build_is_readable() {
        let build = windows_build_number();
        assert!(build >= 19041, "build terbaca: {build}");
        assert!(is_process_loopback_supported());
    }
}
