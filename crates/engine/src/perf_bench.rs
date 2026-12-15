use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::Instant;

use rizuka_dsp::{MicDspChain, NoiseCancelMode, VoicePreset};
use rizuka_soundboard::{SoundPlayMode, create_soundboard_pair, decode_audio_file};

use crate::TARGET_SAMPLE_RATE;
use crate::buffer_mode::BufferMode;
use crate::mixer::{EngineTelemetry, MixerParams, MixerProcessor};
use crate::resampler::{AdaptiveRingResampler, PullStatus};
use crate::virtual_out::StereoFrame;

#[derive(Clone, Debug)]
pub struct SoakReport {
    pub total_frames: u64,
    pub elapsed_secs: f64,
    pub speed_factor: f64,
    pub underruns: u64,
    pub overruns: u64,
    pub non_finite: u64,
}

/// Mengukur jeda nyata dari input capture (`mic_rx`) melewati `MicDspChain` + `MixerProcessor`
/// hingga output render (`out2_rx`) pada mode `BufferMode::Balanced`.
pub fn measure_balanced_pipeline_latency_ms(with_cleaner: bool) -> f64 {
    let mode = BufferMode::Balanced;
    let tick_ms = mode.mixer_tick_ms() as usize; // 4 ms
    let block_frames = (TARGET_SAMPLE_RATE as usize * tick_ms) / 1000; // 192
    let cap_target_fill =
        (TARGET_SAMPLE_RATE as usize * mode.capture_ring_target_ms() as usize) / 1000; // 480
    let out_target_fill = (TARGET_SAMPLE_RATE as usize * mode.ring_target_ms() as usize) / 1000; // 384

    let (mut cap_tx, mut cap_rx) = rtrb::RingBuffer::<StereoFrame>::new(8192);
    let (mut out_tx, mut out_rx) = rtrb::RingBuffer::<StereoFrame>::new(8192);

    let mut mic_res = AdaptiveRingResampler::new(
        TARGET_SAMPLE_RATE,
        TARGET_SAMPLE_RATE,
        block_frames * 2,
        cap_target_fill,
    );
    let mut out_res =
        AdaptiveRingResampler::new(TARGET_SAMPLE_RATE, TARGET_SAMPLE_RATE, 960, out_target_fill);

    let params = MixerParams::default();
    params.mic_volume_pct.store(100, Ordering::Relaxed);
    params.virtual_volume_pct.store(100, Ordering::Relaxed);
    let noise_mode = if with_cleaner {
        NoiseCancelMode::Mid
    } else {
        NoiseCancelMode::None
    };
    params.set_noise_cancel_mode(noise_mode);

    let telemetry = EngineTelemetry::default();
    let mut mixer = MixerProcessor::new(&params);
    let mut dsp = MicDspChain::new(TARGET_SAMPLE_RATE, block_frames);

    let mut mix_in = vec![StereoFrame::default(); block_frames];
    let mut dsp_buf = vec![[0.0f32; 2]; block_frames];
    let mut out1 = vec![StereoFrame::default(); block_frames];
    let mut out2 = vec![StereoFrame::default(); block_frames];
    let mut render_buf = vec![StereoFrame::default(); 480];

    let mut total_pushed = 0usize;
    let mut total_rendered = 0usize;
    let mut sent_at: Option<usize> = None;
    let mut recv_at: Option<usize> = None;

    for ms in 1..=4_000 {
        if ms % 10 == 0 {
            for i in 0..480 {
                // Sinyal 1.5 kHz singkat (20 ms) agar lolos high-pass 80 Hz & noise gate saat cleaner aktif.
                let s = if (2_000..2_020).contains(&ms) {
                    if ms == 2_000 && i == 0 && sent_at.is_none() {
                        sent_at = Some(total_pushed);
                    }
                    0.9 * (i as f32 * std::f32::consts::TAU * 1500.0 / 48_000.0).sin()
                } else {
                    0.0
                };
                let _ = cap_tx.push(StereoFrame { l: s, r: s });
                total_pushed += 1;
            }
        }
        if ms % tick_ms == 0 {
            let _ = mic_res.pull_frames(&mut cap_rx, &mut mix_in);
            if with_cleaner {
                for (d, &s) in dsp_buf.iter_mut().zip(&mix_in) {
                    *d = [s.l, s.r];
                }
                dsp.process_block(noise_mode, VoicePreset::Normal, &mut dsp_buf);
                for (d, &[l, r]) in mix_in.iter_mut().zip(&dsp_buf) {
                    *d = StereoFrame { l, r };
                }
            }
            mixer.process_block(
                &params,
                &telemetry,
                Some(&mix_in),
                None,
                None,
                &mut out1,
                &mut out2,
            );
            for f in &out2 {
                let _ = out_tx.push(*f);
            }
        }
        if ms % 10 == 0 {
            let _ = out_res.pull_frames(&mut out_rx, &mut render_buf);
            for (i, f) in render_buf.iter().enumerate() {
                if recv_at.is_none() && sent_at.is_some() && f.l.abs() > 0.05 {
                    recv_at = Some(total_rendered + i);
                }
            }
            total_rendered += 480;
        }
    }

    let s = sent_at.unwrap_or(0);
    let r = recv_at.unwrap_or(s);
    r.saturating_sub(s) as f64 / 48.0
}

/// Menjalankan simulasi terakselerasi untuk `simulated_seconds` audio penuh 48 kHz stereo
/// dengan clock drift +/-120 ppm, seluruh 8 preset voice changer, RNNoise, dan loop soundboard.
pub fn run_accelerated_soak(simulated_seconds: u64, sound_wav_path: Option<&Path>) -> SoakReport {
    let started = Instant::now();
    let mode = BufferMode::Balanced;
    let block_frames = (TARGET_SAMPLE_RATE as usize * mode.mixer_tick_ms() as usize) / 1000; // 192
    let cap_target_fill =
        (TARGET_SAMPLE_RATE as usize * mode.capture_ring_target_ms() as usize) / 1000; // 480
    let out_target_fill = (TARGET_SAMPLE_RATE as usize * mode.ring_target_ms() as usize) / 1000; // 384

    let (mut cap_tx, mut cap_rx) = rtrb::RingBuffer::<StereoFrame>::new(8192);
    let (mut out_tx, mut out_rx) = rtrb::RingBuffer::<StereoFrame>::new(8192);
    let mut mic_res = AdaptiveRingResampler::new(
        TARGET_SAMPLE_RATE,
        TARGET_SAMPLE_RATE,
        block_frames * 2,
        cap_target_fill,
    );
    let mut out_res = AdaptiveRingResampler::new(
        TARGET_SAMPLE_RATE,
        TARGET_SAMPLE_RATE,
        block_frames * 2,
        out_target_fill,
    );

    for _ in 0..cap_target_fill {
        let _ = cap_tx.push(StereoFrame::default());
    }
    for _ in 0..out_target_fill {
        let _ = out_tx.push(StereoFrame::default());
    }

    let params = MixerParams::default();
    params.set_noise_cancel_mode(NoiseCancelMode::High);
    params.hear_me.store(true, Ordering::Relaxed);
    params.hear_soundboard.store(true, Ordering::Relaxed);

    let telemetry = EngineTelemetry::default();
    let mut mixer = MixerProcessor::new(&params);
    let mut dsp = MicDspChain::new(TARGET_SAMPLE_RATE, block_frames);

    let (mut sb_ctrl, mut sb_player) = create_soundboard_pair(TARGET_SAMPLE_RATE);
    if let Some(wav_path) = sound_wav_path
        && let Ok(samples) = decode_audio_file(wav_path, TARGET_SAMPLE_RATE)
    {
        sb_ctrl.upsert_slot(0, samples, 0.7, SoundPlayMode::Loop);
        sb_ctrl.trigger_slot(0);
    }

    let mut mix_in = vec![StereoFrame::default(); block_frames];
    let mut dsp_buf = vec![[0.0f32; 2]; block_frames];
    let mut sb_raw = vec![[0.0f32; 2]; block_frames];
    let mut sb_buf = vec![StereoFrame::default(); block_frames];
    let mut out1 = vec![StereoFrame::default(); block_frames];
    let mut out2 = vec![StereoFrame::default(); block_frames];
    let mut render_out = vec![StereoFrame::default(); block_frames * 2];

    let total_ticks = (simulated_seconds * TARGET_SAMPLE_RATE as u64) / block_frames as u64;
    let mut underruns = 0u64;
    let mut overruns = 0u64;
    let mut non_finite = 0u64;
    let mut drift_acc = 0.0_f64;
    let mut out_drift_acc = 0.0_f64;

    for tick in 0..total_ticks {
        let in_drift = if tick < total_ticks / 2 { 120.0 } else { -120.0 };
        let out_drift = if tick < total_ticks / 2 { -80.0 } else { 80.0 };

        drift_acc += block_frames as f64 * (1.0 + in_drift * 1e-6);
        let produce_n = drift_acc.floor() as usize;
        drift_acc -= produce_n as f64;
        for i in 0..produce_n {
            let phase = (tick * block_frames as u64 + i as u64) as f32;
            let s = 0.25 * (phase * std::f32::consts::TAU * 220.0 / 48_000.0).sin();
            if cap_tx.push(StereoFrame { l: s, r: s }).is_err() {
                overruns += 1;
            }
        }

        match mic_res.pull_frames(&mut cap_rx, &mut mix_in) {
            PullStatus::Underrun(_) => {
                if tick > 10 {
                    underruns += 1;
                }
            }
            PullStatus::OverrunDropped(_) => overruns += 1,
            _ => {}
        }

        let preset_idx = ((tick / 225_000) % 8) as u8;
        let preset = VoicePreset::from_u8(preset_idx);
        for (d, &s) in dsp_buf.iter_mut().zip(&mix_in) {
            *d = [s.l, s.r];
        }
        let nc_mode = NoiseCancelMode::from_u8(((tick / 150_000) % 4) as u8);
        dsp.process_block(nc_mode, preset, &mut dsp_buf);
        for (d, &[l, r]) in mix_in.iter_mut().zip(&dsp_buf) {
            *d = StereoFrame { l, r };
        }

        sb_player.render_block(&mut sb_raw);
        for (d, &[l, r]) in sb_buf.iter_mut().zip(&sb_raw) {
            *d = StereoFrame { l, r };
        }

        mixer.process_block(
            &params,
            &telemetry,
            Some(&mix_in),
            None,
            Some(&sb_buf),
            &mut out1,
            &mut out2,
        );

        for f in &out2 {
            if !f.l.is_finite() || !f.r.is_finite() {
                non_finite += 1;
            }
            if out_tx.push(*f).is_err() {
                overruns += 1;
            }
        }

        out_drift_acc += block_frames as f64 * (1.0 + out_drift * 1e-6);
        let consume_n = out_drift_acc.floor() as usize;
        out_drift_acc -= consume_n as f64;
        if consume_n > 0 {
            let mut rem = consume_n;
            while rem > 0 {
                let c = rem.min(render_out.len());
                match out_res.pull_frames(&mut out_rx, &mut render_out[..c]) {
                    PullStatus::Underrun(_) => {
                        if tick > 10 {
                            underruns += 1;
                        }
                    }
                    PullStatus::OverrunDropped(_) => overruns += 1,
                    _ => {}
                }
                rem -= c;
            }
        }
    }

    sb_ctrl.stop_all();
    sb_ctrl.collect_garbage();

    let elapsed_secs = started.elapsed().as_secs_f64();
    let total_frames = total_ticks * block_frames as u64;
    SoakReport {
        total_frames,
        elapsed_secs,
        speed_factor: simulated_seconds as f64 / elapsed_secs.max(0.001),
        underruns,
        overruns,
        non_finite,
    }
}
