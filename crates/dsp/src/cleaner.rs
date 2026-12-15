use std::f32::consts::TAU;

use nnnoiseless::DenoiseState;

/// Jumlah sampel per frame yang dibutuhkan oleh RNNoise (`nnnoiseless`) pada 48 kHz (10 ms).
const RNNOISE_FRAME: usize = DenoiseState::FRAME_SIZE;
const PCM16_SCALE: f32 = 32767.0;

/// 4 tingkat Noise Cancelling untuk input mikrofon Rizuka.
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq)]
pub enum NoiseCancelMode {
    /// Mati total (bypass 0% CPU, 0 ms jeda tambahan).
    None,
    /// Ringan: tahan dengung pelan & desis sambil mempertahankan warna suara paling alami.
    Low,
    /// Sedang (rekomendasi): seimbang antara suara jernih dan peredaman kipas/ruangan.
    #[default]
    Mid,
    /// Tinggi: peredaman maksimal untuk kipas kencang, AC, atau keyboard mekanik.
    High,
}

impl NoiseCancelMode {
    pub const ALL: [Self; 4] = [Self::None, Self::Low, Self::Mid, Self::High];

    #[inline]
    pub const fn is_enabled(self) -> bool {
        !matches!(self, Self::None)
    }

    #[inline]
    pub const fn as_u8(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Low => 1,
            Self::Mid => 2,
            Self::High => 3,
        }
    }

    #[inline]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::None,
            1 => Self::Low,
            2 => Self::Mid,
            3 => Self::High,
            _ => Self::Mid,
        }
    }

    #[inline]
    pub const fn next(self) -> Self {
        match self {
            Self::None => Self::Low,
            Self::Low => Self::Mid,
            Self::Mid => Self::High,
            Self::High => Self::None,
        }
    }
}

/// Profil parameter DSP tetap untuk masing-masing tingkat Noise Cancelling.
#[derive(Copy, Clone)]
struct CleanerProfile {
    /// Proporsi sinyal hasil RNNoise saat berbicara (`0.0..=1.0`, makin rendah = vokal makin alami).
    rnnoise_wet_speech: f32,
    /// Proporsi sinyal hasil RNNoise saat diam/bising (`0.0..=1.0`, mencegah desis mentah bocor).
    rnnoise_wet_idle: f32,
    /// Redaman ekstra saat VAD sangat rendah (< 0.25).
    non_speech_floor: f32,
    /// Ambang buka gate berbasis amplitudo envelope.
    open_thresh: f32,
    /// Ambang buka gate berbantu VAD RNNoise (menjaga suara vokal pelan tetap lolos).
    vad_open_thresh: f32,
    vad_min: f32,
    /// Lantai gain minimum saat gate tertutup (`> 0.0` = soft expander natural, `0.0` = senyap penuh).
    gate_floor: f32,
    hold_samples: usize,
    release_coeff: f32,
}

/// Filter High-Pass Butterworth orde-2 (12 dB/oktaf) untuk memotong gemuruh rendah dengan bersih.
#[derive(Copy, Clone, Default)]
struct BiquadHp {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl BiquadHp {
    fn new(sample_rate: f32, cutoff_hz: f32) -> Self {
        let w0 = TAU * (cutoff_hz / sample_rate).clamp(0.0005, 0.45);
        let cos_w0 = w0.cos();
        // Butterworth Q = 1 / sqrt(2) => sin(w0) / (2 * Q) = sin(w0) / sqrt(2).
        let alpha = w0.sin() * std::f32::consts::FRAC_1_SQRT_2;
        let a0 = 1.0 + alpha;
        Self {
            b0: ((1.0 + cos_w0) * 0.5) / a0,
            b1: (-(1.0 + cos_w0)) / a0,
            b2: ((1.0 + cos_w0) * 0.5) / a0,
            a1: (-2.0 * cos_w0) / a0,
            a2: (1.0 - alpha) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    #[inline]
    fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// Pembersih suara mikrofon 4 mode:
/// High-Pass Butterworth orde-2 + RNNoise (`nnnoiseless`) dengan wet/dry blend presisi-sampel
/// + Smart Soft-Knee Expander/Gate berbasis envelope dan VAD.
pub struct VoiceCleaner {
    denoise: Box<DenoiseState<'static>>,
    in_buf: [f32; RNNOISE_FRAME],
    out_buf: [f32; RNNOISE_FRAME],
    acc_buf: [f32; RNNOISE_FRAME],
    acc_dry: [f32; RNNOISE_FRAME],
    /// Menyimpan frame dry sebelumnya (`FRAME_{N-1}`) agar tepat sefase (selisih 0 sampel)
    /// dengan keluaran overlap-add 960-sampel milik `nnnoiseless::DenoiseState::process_frame`.
    prev_dry: [f32; RNNOISE_FRAME],
    acc_len: usize,

    out_ring: [f32; RNNOISE_FRAME * 2],
    dry_ring: [f32; RNNOISE_FRAME * 2],
    ring_read: usize,
    ring_write: usize,
    ring_count: usize,

    // Pre-computed 2nd-order Butterworth HPF untuk Low (75 Hz), Mid (90 Hz), High (115 Hz).
    hp_low: BiquadHp,
    hp_mid: BiquadHp,
    hp_high: BiquadHp,
    active_hp_mode: NoiseCancelMode,

    // Pre-computed profil per mode (nol hitung exp/trig di audio thread).
    prof_low: CleanerProfile,
    prof_mid: CleanerProfile,
    prof_high: CleanerProfile,
    attack_coeff: f32,

    // State Smart Expander / Noise Gate
    env_level: f32,
    gate_gain: f32,
    vad_smooth: f32,
    hold_samples_left: usize,
    primed: bool,
}

impl VoiceCleaner {
    pub fn new(sample_rate: u32) -> Self {
        let sr = sample_rate.max(8_000) as f32;
        let coeff = |secs: f32| 1.0 - (-1.0 / (sr * secs).max(1.0)).exp();

        let prof_low = CleanerProfile {
            rnnoise_wet_speech: 0.50,
            rnnoise_wet_idle: 0.85,
            non_speech_floor: 0.55,
            open_thresh: 0.0120,
            vad_open_thresh: 0.0065,
            vad_min: 0.35,
            gate_floor: 0.12, // ~-18 dB soft expander agar ruangan tetap natural tanpa bising
            hold_samples: (sr * 0.280) as usize,
            release_coeff: coeff(0.180),
        };
        let prof_mid = CleanerProfile {
            rnnoise_wet_speech: 0.78,
            rnnoise_wet_idle: 0.96,
            non_speech_floor: 0.35,
            open_thresh: 0.0150,
            vad_open_thresh: 0.0075,
            vad_min: 0.45,
            gate_floor: 0.0,
            hold_samples: (sr * 0.220) as usize,
            release_coeff: coeff(0.130),
        };
        let prof_high = CleanerProfile {
            rnnoise_wet_speech: 0.96,
            rnnoise_wet_idle: 1.0,
            non_speech_floor: 0.10,
            open_thresh: 0.0200,
            vad_open_thresh: 0.0095,
            vad_min: 0.58,
            gate_floor: 0.0,
            hold_samples: (sr * 0.165) as usize,
            release_coeff: coeff(0.090),
        };

        Self {
            denoise: DenoiseState::new(),
            in_buf: [0.0; RNNOISE_FRAME],
            out_buf: [0.0; RNNOISE_FRAME],
            acc_buf: [0.0; RNNOISE_FRAME],
            acc_dry: [0.0; RNNOISE_FRAME],
            prev_dry: [0.0; RNNOISE_FRAME],
            acc_len: 0,
            out_ring: [0.0; RNNOISE_FRAME * 2],
            dry_ring: [0.0; RNNOISE_FRAME * 2],
            ring_read: 0,
            ring_write: 0,
            ring_count: 0,
            hp_low: BiquadHp::new(sr, 85.0),
            hp_mid: BiquadHp::new(sr, 100.0),
            hp_high: BiquadHp::new(sr, 125.0),
            active_hp_mode: NoiseCancelMode::Mid,
            prof_low,
            prof_mid,
            prof_high,
            attack_coeff: coeff(0.0035),
            env_level: 0.0,
            gate_gain: 0.0,
            vad_smooth: 0.0,
            hold_samples_left: 0,
            primed: false,
        }
    }

    /// Mengatur ulang state internal bebas-alokasi (dipanggil saat dimatikan atau mikrofon terputus).
    pub fn reset(&mut self) {
        self.in_buf.fill(0.0);
        for _ in 0..3 {
            let _ = self.denoise.process_frame(&mut self.out_buf, &self.in_buf);
        }
        self.out_buf.fill(0.0);
        self.acc_buf.fill(0.0);
        self.acc_dry.fill(0.0);
        self.prev_dry.fill(0.0);
        self.acc_len = 0;
        self.out_ring.fill(0.0);
        self.dry_ring.fill(0.0);
        self.ring_read = 0;
        self.ring_write = 0;
        self.ring_count = 0;
        self.hp_low.reset();
        self.hp_mid.reset();
        self.hp_high.reset();
        self.env_level = 0.0;
        self.gate_gain = 0.0;
        self.vad_smooth = 0.0;
        self.hold_samples_left = 0;
        self.primed = false;
    }

    /// Memproses blok sinyal mono `f32` (`-1.0..=1.0`) secara in-place tanpa alokasi.
    pub fn process_mono(&mut self, mode: NoiseCancelMode, samples: &mut [f32]) {
        if !mode.is_enabled() {
            return;
        }

        // Bila mode berubah antar Low/Mid/High, sinkronkan state HPF aktif tanpa mereset RNNoise
        // agar perpindahan tingkat noise cancelling berlangsung mulus tanpa jeda audio.
        if mode != self.active_hp_mode {
            match mode {
                NoiseCancelMode::Low => self.hp_low.reset(),
                NoiseCancelMode::Mid => self.hp_mid.reset(),
                NoiseCancelMode::High => self.hp_high.reset(),
                NoiseCancelMode::None => {}
            }
            self.active_hp_mode = mode;
        }

        let prof = match mode {
            NoiseCancelMode::Low => self.prof_low,
            NoiseCancelMode::Mid => self.prof_mid,
            NoiseCancelMode::High => self.prof_high,
            NoiseCancelMode::None => return,
        };

        for s in samples.iter_mut() {
            let x = if s.is_finite() { *s } else { 0.0 };

            // 1. High-pass Butterworth orde-2 sesuai tingkat mode.
            let hp = match mode {
                NoiseCancelMode::Low => self.hp_low.process(x),
                NoiseCancelMode::Mid => self.hp_mid.process(x),
                NoiseCancelMode::High => self.hp_high.process(x),
                NoiseCancelMode::None => x,
            };

            self.acc_dry[self.acc_len] = hp;
            self.acc_buf[self.acc_len] = hp * PCM16_SCALE;
            self.acc_len += 1;

            if self.acc_len == RNNOISE_FRAME {
                self.in_buf.copy_from_slice(&self.acc_buf);
                let vad = self.denoise.process_frame(&mut self.out_buf, &self.in_buf);
                self.vad_smooth = self.vad_smooth * 0.45 + vad * 0.55;
                self.acc_len = 0;

                // Buang artefak fade-in frame pertama RNNoise sesuai dokumentasi crate.
                // `out_buf` hasil overlap-add RNNoise adalah versi bersih dari `prev_dry`
                // (`FRAME_{N-1}`), sehingga keduanya tepat sefase tanpa comb-filter.
                if !self.primed {
                    self.primed = true;
                    for _ in 0..RNNOISE_FRAME {
                        self.push_pair(0.0, 0.0);
                    }
                } else {
                    for i in 0..RNNOISE_FRAME {
                        let norm = (self.out_buf[i] / PCM16_SCALE).clamp(-1.0, 1.0);
                        let dry = self.prev_dry[i].clamp(-1.0, 1.0);
                        self.push_pair(norm, dry);
                    }
                }
                self.prev_dry.copy_from_slice(&self.acc_dry);
            }

            let (wet_sample, dry_sample) = self.pop_pair_or_zero();

            // 2. Campuran wet/dry adaptif selaras sampel: saat bicara menjaga udara vokal alami,
            // saat diam/bising meredam lebih dalam agar desis kipas & dengung tidak bocor.
            let voice_presence = ((self.vad_smooth - 0.15) / 0.55).clamp(0.0, 1.0);
            let eff_wet = prof.rnnoise_wet_idle
                + (prof.rnnoise_wet_speech - prof.rnnoise_wet_idle) * voice_presence;
            let vad_scale = if self.vad_smooth < 0.25 {
                let t = (self.vad_smooth / 0.25).clamp(0.0, 1.0);
                prof.non_speech_floor + (1.0 - prof.non_speech_floor) * t
            } else {
                1.0
            };
            let blended = (wet_sample * eff_wet + dry_sample * (1.0 - eff_wet)) * vad_scale;

            // 3. Smart Soft-Knee Expander / Noise Gate.
            *s = self.apply_noise_gate(blended, wet_sample, prof);
        }
    }

    #[inline]
    fn push_pair(&mut self, wet: f32, dry: f32) {
        let len = self.out_ring.len();
        if self.ring_count >= len {
            self.ring_read += 1;
            if self.ring_read >= len {
                self.ring_read = 0;
            }
            self.ring_count -= 1;
        }
        self.out_ring[self.ring_write] = wet;
        self.dry_ring[self.ring_write] = dry;
        self.ring_write += 1;
        if self.ring_write >= len {
            self.ring_write = 0;
        }
        self.ring_count += 1;
    }

    #[inline]
    fn pop_pair_or_zero(&mut self) -> (f32, f32) {
        if self.ring_count == 0 {
            (0.0, 0.0)
        } else {
            let w = self.out_ring[self.ring_read];
            let d = self.dry_ring[self.ring_read];
            self.ring_read += 1;
            if self.ring_read >= self.out_ring.len() {
                self.ring_read = 0;
            }
            self.ring_count -= 1;
            (w, d)
        }
    }

    #[inline]
    fn apply_noise_gate(&mut self, output_sample: f32, detect_sample: f32, prof: CleanerProfile) -> f32 {
        // Deteksi envelope memakai sinyal hasil RNNoise dengan attack ~2.6 ms (halus terhadap
        // lonjakan acak 1-sampel white noise namun tetap instan menangkap konsonan ucapan).
        let abs_s = detect_sample.abs();
        let env_coeff = if abs_s > self.env_level { 0.008 } else { 0.0025 };
        self.env_level += (abs_s - self.env_level) * env_coeff;

        let speech_detected = self.env_level > prof.open_thresh
            || (self.vad_smooth > prof.vad_min && self.env_level > prof.vad_open_thresh);

        if speech_detected {
            self.hold_samples_left = prof.hold_samples;
        } else if self.hold_samples_left > 0 {
            self.hold_samples_left -= 1;
        }

        let target_gate = if speech_detected || self.hold_samples_left > 0 {
            1.0
        } else {
            prof.gate_floor
        };

        let coeff = if target_gate > self.gate_gain {
            self.attack_coeff
        } else {
            prof.release_coeff
        };
        self.gate_gain += (target_gate - self.gate_gain) * coeff;
        if prof.gate_floor == 0.0 && target_gate == 0.0 && self.gate_gain < 1e-4 {
            self.gate_gain = 0.0;
        }
        output_sample * self.gate_gain
    }
}
