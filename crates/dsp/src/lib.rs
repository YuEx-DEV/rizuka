//! Modul pemrosesan suara (DSP) real-time untuk mikrofon Rizuka:
//! - Pembersih suara 4 mode (`None`, `Low`, `Mid`, `High`: High-Pass Butterworth + RNNoise + Smart Gate)
//! - 8 preset pengubah suara (*Voice Changer*) berkejernihan studio

pub mod cleaner;
pub mod voice;

pub use cleaner::{NoiseCancelMode, VoiceCleaner};
pub use voice::{VoiceChanger, VoicePreset};

/// Rantai pemrosesan mikrofon lengkap yang dialokasikan sekali dan berjalan bebas-alokasi
/// di dalam audio mixer thread.
pub struct MicDspChain {
    cleaner: VoiceCleaner,
    changer: VoiceChanger,
    mono_buf: Vec<f32>,
    fade_buf: Vec<[f32; 2]>,
    last_noise_mode: NoiseCancelMode,
    last_preset: VoicePreset,
    crossfade_pos: usize,
    crossfade_len: usize,
}

impl MicDspChain {
    pub fn new(sample_rate: u32, max_block_frames: usize) -> Self {
        let cap = max_block_frames.max(512);
        let cf_len = ((sample_rate as usize * 5) / 1000).max(32);
        Self {
            cleaner: VoiceCleaner::new(sample_rate),
            changer: VoiceChanger::new(sample_rate),
            mono_buf: vec![0.0; cap],
            fade_buf: vec![[0.0, 0.0]; cap],
            last_noise_mode: NoiseCancelMode::None,
            last_preset: VoicePreset::Normal,
            crossfade_pos: cf_len,
            crossfade_len: cf_len,
        }
    }

    /// Mengatur ulang seluruh state filter & delay (dipanggil saat mic di-mute atau putus).
    pub fn reset(&mut self) {
        self.cleaner.reset();
        self.changer.reset();
        self.crossfade_pos = self.crossfade_len;
    }

    /// Memproses blok stereo mikrofon secara in-place.
    /// Jika `noise_mode == NoiseCancelMode::None` dan `preset == VoicePreset::Normal`,
    /// jalur dilewati total (0% CPU, 0 ms jeda tambahan).
    pub fn process_block(
        &mut self,
        noise_mode: NoiseCancelMode,
        preset: VoicePreset,
        frames: &mut [[f32; 2]],
    ) {
        if frames.is_empty() {
            return;
        }

        if noise_mode != self.last_noise_mode {
            let was_enabled = self.last_noise_mode.is_enabled();
            let now_enabled = noise_mode.is_enabled();
            if was_enabled && !now_enabled {
                self.cleaner.reset();
            }
            if was_enabled != now_enabled {
                self.crossfade_pos = 0;
            }
            self.last_noise_mode = noise_mode;
        }

        if preset != self.last_preset {
            self.changer.reset();
            self.last_preset = preset;
            self.crossfade_pos = 0;
        }

        // Bypass total bila kedua fitur sedang mati (0% CPU).
        if !noise_mode.is_enabled() && preset == VoicePreset::Normal {
            self.crossfade_pos = self.crossfade_len;
            return;
        }

        let n = frames.len().min(self.mono_buf.len());
        let doing_fade = self.crossfade_pos < self.crossfade_len;
        if doing_fade {
            self.fade_buf[..n].copy_from_slice(&frames[..n]);
        }

        for (dst, &[l, r]) in self.mono_buf[..n].iter_mut().zip(&frames[..n]) {
            *dst = (l + r) * 0.5;
        }

        if noise_mode.is_enabled() {
            self.cleaner.process_mono(noise_mode, &mut self.mono_buf[..n]);
        }

        if preset != VoicePreset::Normal {
            self.changer
                .process_mono_to_stereo(preset, &self.mono_buf[..n], &mut frames[..n]);
        } else {
            for (dst, &s) in frames[..n].iter_mut().zip(&self.mono_buf[..n]) {
                *dst = [s, s];
            }
        }

        if doing_fade {
            for (i, frame) in frames[..n].iter_mut().enumerate() {
                if self.crossfade_pos >= self.crossfade_len {
                    break;
                }
                let t = (self.crossfade_pos + 1) as f32 / self.crossfade_len as f32;
                let prev = self.fade_buf[i];
                frame[0] = prev[0] * (1.0 - t) + frame[0] * t;
                frame[1] = prev[1] * (1.0 - t) + frame[1] * t;
                self.crossfade_pos += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use super::*;

    fn make_sine_frames(frames: usize, freq: f32, amp: f32) -> Vec<[f32; 2]> {
        (0..frames)
            .map(|i| {
                let s = (i as f32 * TAU * freq / 48_000.0).sin() * amp;
                [s, s]
            })
            .collect()
    }

    fn make_fan_noise(frames: usize) -> Vec<[f32; 2]> {
        let mut rng = 0x1357_9BDF_u32;
        let mut out = vec![[0.0f32; 2]; frames];
        for (i, slot) in out.iter_mut().enumerate() {
            rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
            let white = (((rng >> 16) as i16 as f32) / 32768.0) * 0.015;
            let hum = (i as f32 * TAU * 60.0 / 48_000.0).sin() * 0.010;
            *slot = [white + hum, white + hum];
        }
        out
    }

    fn rms_energy(frames: &[[f32; 2]]) -> f32 {
        let sum: f32 = frames.iter().map(|f| f[0] * f[0]).sum();
        (sum / frames.len().max(1) as f32).sqrt()
    }

    fn zero_crossings(frames: &[[f32; 2]]) -> usize {
        frames
            .windows(2)
            .filter(|w| (w[0][0] >= 0.0) != (w[1][0] >= 0.0))
            .count()
    }

    #[test]
    fn normal_bypass_leaves_audio_bit_exact() {
        let mut chain = MicDspChain::new(48_000, 512);
        let original = make_sine_frames(480, 440.0, 0.35);
        let mut buf = original.clone();

        chain.process_block(NoiseCancelMode::None, VoicePreset::Normal, &mut buf);
        assert_eq!(buf, original);
    }

    #[test]
    fn noise_cancel_modes_scale_suppression_from_low_to_high_and_preserve_speech() {
        let mut out_rms = [0.0f32; 3];
        let modes = [
            NoiseCancelMode::Low,
            NoiseCancelMode::Mid,
            NoiseCancelMode::High,
        ];
        let noise_in = make_fan_noise(48_000);
        let noise_in_rms = rms_energy(&noise_in[24_000..]);

        for (idx, mode) in modes.into_iter().enumerate() {
            let mut chain = MicDspChain::new(48_000, 512);
            let mut noise_blocks = noise_in.clone();
            for chunk in noise_blocks.chunks_mut(240) {
                chain.process_block(mode, VoicePreset::Normal, chunk);
            }
            out_rms[idx] = rms_energy(&noise_blocks[24_000..]);
            assert!(
                out_rms[idx] < noise_in_rms * 0.35,
                "mode {mode:?} tidak cukup menekan bising: in={noise_in_rms}, out={}",
                out_rms[idx]
            );

            // Pastikan suara manusia sintetis tetap jelas di semua mode Low/Mid/High.
            let mut speech: Vec<[f32; 2]> = (0..24_000)
                .map(|i| {
                    let t = i as f32 * TAU / 48_000.0;
                    let s = (t * 180.0).sin() * 0.22 + (t * 360.0).sin() * 0.12;
                    [s, s]
                })
                .collect();
            for chunk in speech.chunks_mut(240) {
                chain.process_block(mode, VoicePreset::Normal, chunk);
            }
            let speech_out_rms = rms_energy(&speech[12_000..]);
            assert!(
                speech_out_rms > 0.08,
                "suara manusia ikut hilang di mode {mode:?}: rms={speech_out_rms}"
            );
        }

        // Low harus menyisakan lantai lebih alami daripada Mid/High, dan High paling ketat.
        assert!(
            out_rms[0] >= out_rms[1] && out_rms[1] >= out_rms[2],
            "urutan peredaman harus Low >= Mid >= High (sisa noise): {:?}",
            out_rms
        );

        // Uji keselarasan fase wet/dry mode Low: pada 350 Hz (10 ms = 3.5 siklus = berlawanan fase
        // bila meleset 1 frame!), campuran 50/50 yang sefase harus tetap kuat tanpa pembatalan fase.
        let mut chain_phase = MicDspChain::new(48_000, 512);
        let mut tone_350 = make_sine_frames(24_000, 350.0, 0.35);
        for chunk in tone_350.chunks_mut(240) {
            chain_phase.process_block(NoiseCancelMode::Low, VoicePreset::Normal, chunk);
        }
        let rms_350 = rms_energy(&tone_350[12_000..]);
        assert!(
            rms_350 > 0.19,
            "indikasi salah fase wet/dry (comb-filter 350 Hz) di mode Low: rms={rms_350}"
        );
    }

    #[test]
    fn all_8_presets_run_safely_and_change_audio_as_expected() {
        for preset in VoicePreset::ALL {
            let mut chain = MicDspChain::new(48_000, 512);
            let mut frames = make_sine_frames(14_400, 300.0, 0.35);
            for chunk in frames.chunks_mut(240) {
                chain.process_block(NoiseCancelMode::None, preset, chunk);
            }
            for &[l, r] in &frames {
                assert!(
                    l.is_finite() && r.is_finite(),
                    "{preset:?} menghasilkan NaN/Inf"
                );
                assert!(
                    l.abs() <= 1.0 && r.abs() <= 1.0,
                    "{preset:?} melebihi batas +/-1.0"
                );
            }
            let energy = rms_energy(&frames[4800..]);
            assert!(energy > 0.08, "{preset:?} terlalu senyap: {energy}");
            assert!(energy < 0.75, "{preset:?} terlalu keras/bocor: {energy}");
        }

        // Bandingkan pitch Chipmunk vs Normal vs Berat lewat zero-crossing rate.
        let mut chain_hi = MicDspChain::new(48_000, 512);
        let mut hi = make_sine_frames(14_400, 300.0, 0.35);
        for chunk in hi.chunks_mut(240) {
            chain_hi.process_block(NoiseCancelMode::None, VoicePreset::Chipmunk, chunk);
        }

        let normal = make_sine_frames(14_400, 300.0, 0.35);

        let mut chain_lo = MicDspChain::new(48_000, 512);
        let mut lo = make_sine_frames(14_400, 300.0, 0.35);
        for chunk in lo.chunks_mut(240) {
            chain_lo.process_block(NoiseCancelMode::None, VoicePreset::Berat, chunk);
        }

        let zc_hi = zero_crossings(&hi[4800..]);
        let zc_norm = zero_crossings(&normal[4800..]);
        let zc_lo = zero_crossings(&lo[4800..]);
        assert!(
            zc_hi > zc_norm + 20,
            "Chipmunk harus lebih tinggi: hi={zc_hi}, norm={zc_norm}"
        );
        assert!(
            zc_lo + 20 < zc_norm,
            "Berat harus lebih rendah: lo={zc_lo}, norm={zc_norm}"
        );

        // Pastikan Echo & Gua masih memantulkan ekor suara setelah input menjadi diam.
        for reverb_preset in [VoicePreset::Echo, VoicePreset::Gua] {
            let mut chain = MicDspChain::new(48_000, 512);
            let mut impulse = make_sine_frames(4800, 400.0, 0.5);
            impulse.extend(vec![[0.0, 0.0]; 19_200]); // 400 ms diam sesudahnya
            for chunk in impulse.chunks_mut(240) {
                chain.process_block(NoiseCancelMode::None, reverb_preset, chunk);
            }
            let tail_rms = rms_energy(&impulse[10_000..16_000]);
            assert!(
                tail_rms > 0.005,
                "{reverb_preset:?} tidak meninggalkan ekor pantulan: {tail_rms}"
            );
        }
    }
}
