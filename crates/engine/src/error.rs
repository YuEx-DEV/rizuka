use thiserror::Error;

/// Kesalahan yang dapat terjadi pada mesin audio Rizuka.
#[derive(Debug, Error)]
pub enum EngineError {
    #[error("Kesalahan WASAPI: {0}")]
    Wasapi(#[from] wasapi::WasapiError),

    #[error("Kesalahan Windows API: {0}")]
    Windows(#[from] windows::core::Error),

    #[error("Perangkat audio tidak ditemukan: {0}")]
    DeviceNotFound(String),

    #[error("Gagal memulai thread audio: {0}")]
    ThreadSpawn(#[from] std::io::Error),
}
