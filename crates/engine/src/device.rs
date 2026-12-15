use wasapi::{DeviceEnumerator, DeviceState, Direction, Role, initialize_mta};

use crate::error::EngineError;

/// Informasi ringkas perangkat audio aktif di Windows.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub is_virtual_cable: bool,
    pub is_headphone: bool,
}

/// Memastikan COM MTA aktif pada thread pemanggil (aman dipanggil berulang).
pub fn ensure_com_mta() {
    let _ = initialize_mta();
}

/// Mengambil daftar semua perangkat input (Mic / Capture) yang aktif.
pub fn list_capture_devices() -> Result<Vec<AudioDeviceInfo>, EngineError> {
    list_devices_by_direction(Direction::Capture)
}

/// Mengambil daftar semua perangkat output (Speaker / Headset / VB-Cable Render) yang aktif.
pub fn list_render_devices() -> Result<Vec<AudioDeviceInfo>, EngineError> {
    list_devices_by_direction(Direction::Render)
}

/// Mencari perangkat output VB-Cable (`CABLE Input`) jika sudah terpasang.
pub fn find_virtual_cable_render_device() -> Result<Option<AudioDeviceInfo>, EngineError> {
    let devices = list_render_devices()?;
    Ok(devices.into_iter().find(|d| d.is_virtual_cable))
}

fn list_devices_by_direction(direction: Direction) -> Result<Vec<AudioDeviceInfo>, EngineError> {
    ensure_com_mta();
    let enumerator = DeviceEnumerator::new()?;

    let default_id = enumerator
        .get_default_device_for_role(direction, Role::Console)
        .and_then(|d| d.get_id())
        .ok();

    let collection = enumerator.get_device_collection(direction)?;
    let mut devices = Vec::new();

    for item in &collection {
        let Ok(dev) = item else { continue };
        if dev.get_state().ok() != Some(DeviceState::Active) {
            continue;
        }
        let Ok(id) = dev.get_id() else { continue };
        let name = dev
            .get_friendlyname()
            .unwrap_or_else(|_| "Perangkat Tidak Dikenal".to_string());

        let lower = name.to_ascii_lowercase();
        let is_virtual_cable =
            lower.contains("cable input") || lower.contains("vb-audio virtual cable");
        let is_headphone = lower.contains("headphone")
            || lower.contains("headset")
            || lower.contains("earphone")
            || lower.contains("iem");
        let is_default = default_id.as_deref() == Some(id.as_str());

        devices.push(AudioDeviceInfo {
            id,
            name,
            is_default,
            is_virtual_cable,
            is_headphone,
        });
    }

    // Urutkan agar perangkat default berada di paling atas.
    devices.sort_by(|a, b| b.is_default.cmp(&a.is_default).then_with(|| a.name.cmp(&b.name)));
    Ok(devices)
}
