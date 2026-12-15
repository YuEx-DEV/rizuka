//! Mesin audio real-time untuk Rizuka.

pub mod app_capture;
pub mod app_discovery;
pub mod buffer_mode;
pub mod capture;
pub mod device;
pub mod engine;
pub mod error;
pub mod logger;
pub mod mixer;
pub mod mmcss;
pub mod perf_bench;
pub mod resampler;
pub mod virtual_out;

pub use app_discovery::{
    AudioAppInfo, CHAT_APP_ECHO_WARNING, is_chat_app_exe, is_process_loopback_supported,
    list_audio_applications, windows_build_number,
};
pub use buffer_mode::BufferMode;
pub use device::{
    AudioDeviceInfo, find_virtual_cable_render_device, list_capture_devices, list_render_devices,
};
pub use engine::{
    EngineConfig, Out2PreviewTap, RizukaEngine, SoundboardBank, SoundboardTrigger,
};
pub use rizuka_dsp::{NoiseCancelMode, VoicePreset};
pub use rizuka_soundboard::{PcmFrame, SoundClip, SoundboardPlayState};
pub use error::EngineError;
pub use logger::AudioRole;
pub use mixer::{
    EngineTelemetry, MIC_MAX_VOLUME_PCT, MixerParams, MixerProcessor, MixerRouteState,
    perceptual_pct_to_gain,
};
pub use resampler::{AdaptiveRingResampler, PullStatus};
pub use virtual_out::{
    NullOutputSink, OutputLoopContext, PacedNullOutputSink, StereoFrame, VirtualOutputSink,
    WasapiOutputSink, play_stereo_preview_once,
};

/// Sample rate standar internal mesin audio Rizuka (Hz).
pub const TARGET_SAMPLE_RATE: u32 = 48_000;

/// Jumlah kanal standar internal mesin audio Rizuka (Stereo).
pub const TARGET_CHANNELS: u16 = 2;

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU64};

    use super::*;
    use crate::capture::bytes_to_stereo_frames;
    use crate::logger::AudioLogEvent;

    #[test]
    fn mono_bytes_duplicate_to_both_channels() {
        let mut raw = Vec::new();
        raw.extend_from_slice(&0.25f32.to_le_bytes());
        raw.extend_from_slice(&(-0.5f32).to_le_bytes());

        let mut out = [StereoFrame::default(); 2];
        bytes_to_stereo_frames(&raw, 1, &mut out);

        assert_eq!(out[0], StereoFrame { l: 0.25, r: 0.25 });
        assert_eq!(out[1], StereoFrame { l: -0.5, r: -0.5 });
    }

    #[test]
    fn stereo_bytes_preserve_left_and_right() {
        let mut raw = Vec::new();
        raw.extend_from_slice(&0.3f32.to_le_bytes());
        raw.extend_from_slice(&(-0.8f32).to_le_bytes());

        let mut out = [StereoFrame::default(); 1];
        bytes_to_stereo_frames(&raw, 2, &mut out);

        assert_eq!(out[0], StereoFrame { l: 0.3, r: -0.8 });
    }

    #[test]
    fn null_output_sink_consumes_ringbuffer_frames() {
        let (mut tx, mut rx) = rtrb::RingBuffer::<StereoFrame>::new(64);
        for i in 0..16 {
            let v = i as f32 / 16.0;
            tx.push(StereoFrame { l: v, r: -v }).unwrap();
        }

        let (mut log_tx, _log_rx) = rtrb::RingBuffer::<AudioLogEvent>::new(16);
        let stop = Arc::new(AtomicBool::new(false));
        let connected = AtomicBool::new(false);
        let needs_audio = AtomicBool::new(true);
        let underrun = AtomicU64::new(0);
        let overrun = AtomicU64::new(0);

        let mut sink = NullOutputSink::new(TARGET_SAMPLE_RATE, Some(16));
        let ctx = OutputLoopContext {
            stop_flag: &stop,
            connected: &connected,
            needs_audio: &needs_audio,
            underrun_count: &underrun,
            overrun_count: &overrun,
            log_tx: &mut log_tx,
            buffer_mode: BufferMode::Balanced,
        };

        sink.run(&mut rx, ctx).unwrap();
        assert_eq!(sink.frames_consumed, 16);
    }
}
