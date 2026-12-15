//! Modul soundboard (decode streaming kompak & playback real-time) untuk Rizuka.

pub mod decode;
pub mod error;
pub mod player;
pub mod presets;

pub use decode::{
    PcmFrame, SoundClip, StereoSample, decode_audio_bytes, decode_audio_file, f32_to_i16,
};
pub use error::SoundboardError;
pub use player::{
    MAX_ACTIVE_VOICES, MAX_SOUNDBOARD_SLOTS, SoundCommand, SoundPlayMode, SoundboardController,
    SoundboardPlayState, SoundboardPlayer, create_soundboard_pair,
};
pub use presets::{
    BUILTIN_SOUNDS, BuiltinSoundSpec, ensure_builtin_wav_assets, synthesize_builtin_wav,
};
