use thiserror::Error;

/// Kesalahan saat memuat, mendekode, atau memutar klip soundboard.
#[derive(Debug, Error)]
pub enum SoundboardError {
    #[error("Gagal membaca berkas suara: {0}")]
    Io(#[from] std::io::Error),

    #[error("Format atau isi audio tidak dapat dibaca: {0}")]
    Decode(String),

    #[error("Berkas tidak memiliki jalur audio yang valid")]
    NoAudioTrack,

    #[error("Berkas audio kosong (0 sampel)")]
    EmptyAudio,

    #[error("Gagal menyesuaikan sample rate klip: {0}")]
    Resample(String),
}
