use std::f32::consts::TAU;

/// 8 pilihan preset efek suara (Voice Changer) di Rizuka.
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq)]
pub enum VoicePreset {
    #[default]
    Normal,
    Chipmunk,
    Berat,
    Robot,
    Radio,
    Echo,
    Gua,
    Distorsi,
}

impl VoicePreset {
    pub const ALL: [VoicePreset; 8] = [
        VoicePreset::Normal,
        VoicePreset::Chipmunk,
        VoicePreset::Berat,
        VoicePreset::Robot,
        VoicePreset::Radio,
        VoicePreset::Echo,
        VoicePreset::Gua,
        VoicePreset::Distorsi,
    ];

    /// Nama singkat default (Bahasa Indonesia, sesuai `design/Rizuka.html`).
    pub const fn display_name(self) -> &'static str {
        match self {
            VoicePreset::Normal => "Normal",
            VoicePreset::Chipmunk => "Chipmunk",
            VoicePreset::Berat => "Berat",
            VoicePreset::Robot => "Robot",
            VoicePreset::Radio => "Radio",
            VoicePreset::Echo => "Echo",
            VoicePreset::Gua => "Gua",
            VoicePreset::Distorsi => "Distorsi",
        }
    }

    #[inline]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            0 => VoicePreset::Normal,
            1 => VoicePreset::Chipmunk,
            2 => VoicePreset::Berat,
            3 => VoicePreset::Robot,
            4 => VoicePreset::Radio,
            5 => VoicePreset::Echo,
            6 => VoicePreset::Gua,
            7 => VoicePreset::Distorsi,
            _ => VoicePreset::Normal,
        }
    }

    #[inline]
    pub const fn as_u8(self) -> u8 {
        match self {
            VoicePreset::Normal => 0,
            VoicePreset::Chipmunk => 1,
            VoicePreset::Berat => 2,
            VoicePreset::Robot => 3,
            VoicePreset::Radio => 4,
            VoicePreset::Echo => 5,
            VoicePreset::Gua => 6,
            VoicePreset::Distorsi => 7,
        }
    }

    #[inline]
    pub const fn next(self) -> Self {
        Self::ALL[(self.as_u8() as usize + 1) % Self::ALL.len()]
    }

    #[inline]
    pub const fn prev(self) -> Self {
        Self::ALL[(self.as_u8() as usize + Self::ALL.len() - 1) % Self::ALL.len()]
    }
}

const PITCH_BUF_LEN: usize = 4096;
const PITCH_BUF_MASK: usize = PITCH_BUF_LEN - 1;
const ONE_THIRD: f32 = 1.0 / 3.0;
const SQRT3_OVER_2: f32 = 0.866_025_4;

/// Pengubah nada (*pitch shifter*) 3-tap tumpang tindih dengan jendela raised-cosine konstan
/// dan interpolasi kubik Hermite 4-titik agar konsonan vokal tetap tajam dan minim getaran fase.
struct TriTapPitchShifter {
    buf: Vec<f32>,
    write_pos: usize,
    phase: f32,
    sample_rate: f32,
}

impl TriTapPitchShifter {
    fn new(sample_rate: u32) -> Self {
        Self {
            buf: vec![0.0; PITCH_BUF_LEN],
            write_pos: 0,
            phase: 0.0,
            sample_rate: sample_rate.max(8_000) as f32,
        }
    }

    fn reset(&mut self) {
        self.buf.fill(0.0);
        self.write_pos = 0;
        self.phase = 0.0;
    }

    #[inline]
    fn process_sample(&mut self, input: f32, pitch_ratio: f32, window_ms: f32) -> f32 {
        let win_samples = (self.sample_rate * window_ms * 0.001).clamp(256.0, 2048.0);
        self.buf[self.write_pos] = input;

        let rate_delta = (1.0 - pitch_ratio) / win_samples;
        let mut p0 = self.phase + rate_delta;
        if p0 >= 1.0 {
            p0 -= 1.0;
        } else if p0 < 0.0 {
            p0 += 1.0;
        }
        self.phase = p0;

        let mut p1 = p0 + ONE_THIRD;
        if p1 >= 1.0 {
            p1 -= 1.0;
        }
        let mut p2 = p1 + ONE_THIRD;
        if p2 >= 1.0 {
            p2 -= 1.0;
        }

        let d0 = p0 * win_samples + 4.0;
        let d1 = p1 * win_samples + 4.0;
        let d2 = p2 * win_samples + 4.0;

        let t0 = read_delay_cubic_pow2(&self.buf, self.write_pos, d0);
        let t1 = read_delay_cubic_pow2(&self.buf, self.write_pos, d1);
        let t2 = read_delay_cubic_pow2(&self.buf, self.write_pos, d2);

        // Identitas trigonometri eksak 3 jendela raised-cosine berjarak 120°:
        // w0 + w1 + w2 == 1.0 tanpa riak amplitudo, cukup 1 panggilan sin_cos() per sampel.
        let (s, c) = (TAU * p0).sin_cos();
        let w0 = (1.0 - c) * ONE_THIRD;
        let w1 = (1.0 + 0.5 * c + SQRT3_OVER_2 * s) * ONE_THIRD;
        let w2 = 1.0 - w0 - w1;

        self.write_pos = (self.write_pos + 1) & PITCH_BUF_MASK;
        t0 * w0 + t1 * w1 + t2 * w2
    }
}

/// Filter Biquad Direct Form II Transposed (stabil & ringan untuk EQ vokal, bandpass, shelf).
#[derive(Copy, Clone, Default)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    fn high_pass(sample_rate: u32, freq: f32, q: f32) -> Self {
        let w0 = TAU * (freq / sample_rate as f32).clamp(0.0005, 0.46);
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q);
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

    fn low_pass(sample_rate: u32, freq: f32, q: f32) -> Self {
        let w0 = TAU * (freq / sample_rate as f32).clamp(0.0005, 0.46);
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q);
        let a0 = 1.0 + alpha;
        Self {
            b0: ((1.0 - cos_w0) * 0.5) / a0,
            b1: (1.0 - cos_w0) / a0,
            b2: ((1.0 - cos_w0) * 0.5) / a0,
            a1: (-2.0 * cos_w0) / a0,
            a2: (1.0 - alpha) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn low_shelf(sample_rate: u32, freq: f32, gain_db: f32) -> Self {
        let a = 10.0f32.powf(gain_db / 40.0);
        let w0 = TAU * (freq / sample_rate as f32).clamp(0.0005, 0.46);
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let sqrt_a2 = 2.0 * a.sqrt() * (sin_w0 * std::f32::consts::FRAC_1_SQRT_2);
        let a0 = (a + 1.0) + (a - 1.0) * cos_w0 + sqrt_a2;
        Self {
            b0: (a * ((a + 1.0) - (a - 1.0) * cos_w0 + sqrt_a2)) / a0,
            b1: (2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0)) / a0,
            b2: (a * ((a + 1.0) - (a - 1.0) * cos_w0 - sqrt_a2)) / a0,
            a1: (-2.0 * ((a - 1.0) + (a + 1.0) * cos_w0)) / a0,
            a2: ((a + 1.0) + (a - 1.0) * cos_w0 - sqrt_a2) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn peaking_eq(sample_rate: u32, freq: f32, q: f32, gain_db: f32) -> Self {
        let a = 10.0f32.powf(gain_db / 40.0);
        let w0 = TAU * (freq / sample_rate as f32).clamp(0.0005, 0.46);
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q);
        let a0 = 1.0 + alpha / a;
        Self {
            b0: (1.0 + alpha * a) / a0,
            b1: (-2.0 * cos_w0) / a0,
            b2: (1.0 - alpha * a) / a0,
            a1: (-2.0 * cos_w0) / a0,
            a2: (1.0 - alpha / a) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

struct CombFilter {
    buf: Vec<f32>,
    idx: usize,
    feedback: f32,
    damp_state: f32,
    damp: f32,
}

impl CombFilter {
    fn new(delay_samples: usize, feedback: f32, damp: f32) -> Self {
        Self {
            buf: vec![0.0; delay_samples.max(16)],
            idx: 0,
            feedback,
            damp_state: 0.0,
            damp,
        }
    }

    fn reset(&mut self) {
        self.buf.fill(0.0);
        self.idx = 0;
        self.damp_state = 0.0;
    }

    #[inline]
    fn process(&mut self, input: f32) -> f32 {
        let out = self.buf[self.idx];
        self.damp_state = out * (1.0 - self.damp) + self.damp_state * self.damp;
        // Cegah angka denormal kecil memperlambat CPU saat ekor reverb meluruh.
        if self.damp_state.abs() < 1e-18 {
            self.damp_state = 0.0;
        }
        self.buf[self.idx] = input + self.damp_state * self.feedback;
        self.idx += 1;
        if self.idx >= self.buf.len() {
            self.idx = 0;
        }
        out
    }
}

struct AllpassFilter {
    buf: Vec<f32>,
    idx: usize,
    feedback: f32,
}

impl AllpassFilter {
    fn new(delay_samples: usize, feedback: f32) -> Self {
        Self {
            buf: vec![0.0; delay_samples.max(8)],
            idx: 0,
            feedback,
        }
    }

    fn reset(&mut self) {
        self.buf.fill(0.0);
        self.idx = 0;
    }

    #[inline]
    fn process(&mut self, input: f32) -> f32 {
        let buf_out = self.buf[self.idx];
        let out = -input + buf_out;
        let next = input + buf_out * self.feedback;
        self.buf[self.idx] = if next.abs() < 1e-18 { 0.0 } else { next };
        self.idx += 1;
        if self.idx >= self.buf.len() {
            self.idx = 0;
        }
        out
    }
}

/// Pemroses 8 preset Voice Changer berkejernihan studio secara real-time tanpa alokasi.
pub struct VoiceChanger {
    sample_rate: u32,
    pitch: TriTapPitchShifter,

    // Chipmunk EQ (bersih, cerah, konsonan jelas)
    chipmunk_hp: Biquad,
    chipmunk_presence: Biquad,
    chipmunk_lp: Biquad,

    // Deep / Berat EQ (sub-rumble cut + dada hangat + presence artikulasi agar tidak mendem)
    berat_hp: Biquad,
    berat_shelf: Biquad,
    berat_presence: Biquad,

    // Robot (resonator harmonik ganda + ring carrier halus + bypass konsonan kering)
    robot_phase: f32,
    robot_comb_lo: CombFilter,
    robot_comb_hi: CombFilter,
    robot_consonant_hp: Biquad,

    // Radio (bandpass 4th-order walkie-talkie + midrange peak + AGC cepat)
    radio_hp1: Biquad,
    radio_hp2: Biquad,
    radio_lp1: Biquad,
    radio_lp2: Biquad,
    radio_mid_peak: Biquad,
    radio_rng: u32,
    radio_env: f32,
    radio_attack: f32,
    radio_release: f32,

    // Echo stereo ping-pong ber-bandpass agar ekor hangat & tidak menumpuk di vokal
    echo_l: Vec<f32>,
    echo_r: Vec<f32>,
    echo_idx_l: usize,
    echo_idx_r: usize,
    echo_lp_l: f32,
    echo_lp_r: f32,
    echo_hp_l: Biquad,
    echo_hp_r: Biquad,

    // Gua / Cave (pre-delay 24 ms + HPF input reverb + Freeverb 4-comb + 3-allpass stereo)
    reverb_predelay: Vec<f32>,
    reverb_predelay_idx: usize,
    reverb_in_hp: Biquad,
    combs_l: [CombFilter; 4],
    combs_r: [CombFilter; 4],
    allpass_l: [AllpassFilter; 3],
    allpass_r: [AllpassFilter; 3],

    // Distorsi (pre-HPF + pre-presence + overdrive asimetris hangat + cabinet LPF + dry blend)
    dist_hp: Biquad,
    dist_pre_mid: Biquad,
    dist_lp: Biquad,
}

impl VoiceChanger {
    pub fn new(sample_rate: u32) -> Self {
        let sr = sample_rate.max(8_000);
        let sr_f = sr as f32;
        let scale = sr_f / 48_000.0;
        let scaled = |n: usize| ((n as f32 * scale).round() as usize).max(8);

        Self {
            sample_rate: sr,
            pitch: TriTapPitchShifter::new(sr),

            chipmunk_hp: Biquad::high_pass(sr, 165.0, 0.707),
            chipmunk_presence: Biquad::peaking_eq(sr, 3_000.0, 1.0, 2.5),
            chipmunk_lp: Biquad::low_pass(sr, 10_500.0, 0.707),

            berat_hp: Biquad::high_pass(sr, 65.0, 0.707),
            berat_shelf: Biquad::low_shelf(sr, 155.0, 3.5),
            berat_presence: Biquad::peaking_eq(sr, 2_800.0, 1.1, 3.5),

            robot_phase: 0.0,
            robot_comb_lo: CombFilter::new(scaled(417), 0.50, 0.22), // ~115 Hz
            robot_comb_hi: CombFilter::new(scaled(209), 0.38, 0.20), // ~230 Hz
            robot_consonant_hp: Biquad::high_pass(sr, 2_800.0, 0.707),

            radio_hp1: Biquad::high_pass(sr, 300.0, 0.707),
            radio_hp2: Biquad::high_pass(sr, 300.0, 0.707),
            radio_lp1: Biquad::low_pass(sr, 3_400.0, 0.707),
            radio_lp2: Biquad::low_pass(sr, 3_400.0, 0.707),
            radio_mid_peak: Biquad::peaking_eq(sr, 1_650.0, 1.2, 4.0),
            radio_rng: 0x9E37_79B9,
            radio_env: 0.0,
            radio_attack: 1.0 - (-1.0 / (sr_f * 0.004)).exp(),
            radio_release: 1.0 - (-1.0 / (sr_f * 0.075)).exp(),

            echo_l: vec![0.0; scaled(10_080)], // 210 ms
            echo_r: vec![0.0; scaled(13_680)], // 285 ms
            echo_idx_l: 0,
            echo_idx_r: 0,
            echo_lp_l: 0.0,
            echo_lp_r: 0.0,
            echo_hp_l: Biquad::high_pass(sr, 260.0, 0.707),
            echo_hp_r: Biquad::high_pass(sr, 260.0, 0.707),

            reverb_predelay: vec![0.0; scaled(1_152)], // 24 ms pre-delay
            reverb_predelay_idx: 0,
            reverb_in_hp: Biquad::high_pass(sr, 220.0, 0.707),
            combs_l: [
                CombFilter::new(scaled(1_557), 0.83, 0.28),
                CombFilter::new(scaled(1_711), 0.82, 0.30),
                CombFilter::new(scaled(1_897), 0.81, 0.33),
                CombFilter::new(scaled(2_053), 0.80, 0.36),
            ],
            combs_r: [
                CombFilter::new(scaled(1_583), 0.83, 0.28),
                CombFilter::new(scaled(1_741), 0.82, 0.30),
                CombFilter::new(scaled(1_931), 0.81, 0.33),
                CombFilter::new(scaled(2_081), 0.80, 0.36),
            ],
            allpass_l: [
                AllpassFilter::new(scaled(556), 0.5),
                AllpassFilter::new(scaled(441), 0.5),
                AllpassFilter::new(scaled(341), 0.5),
            ],
            allpass_r: [
                AllpassFilter::new(scaled(579), 0.5),
                AllpassFilter::new(scaled(463), 0.5),
                AllpassFilter::new(scaled(367), 0.5),
            ],

            dist_hp: Biquad::high_pass(sr, 180.0, 0.707),
            dist_pre_mid: Biquad::peaking_eq(sr, 2_200.0, 1.0, 3.0),
            dist_lp: Biquad::low_pass(sr, 4_800.0, 0.707),
        }
    }

    /// Mengosongkan buffer delay & filter agar preset baru bersih saat berpindah efek.
    pub fn reset(&mut self) {
        self.pitch.reset();
        self.chipmunk_hp.reset();
        self.chipmunk_presence.reset();
        self.chipmunk_lp.reset();
        self.berat_hp.reset();
        self.berat_shelf.reset();
        self.berat_presence.reset();
        self.robot_phase = 0.0;
        self.robot_comb_lo.reset();
        self.robot_comb_hi.reset();
        self.robot_consonant_hp.reset();
        self.radio_hp1.reset();
        self.radio_hp2.reset();
        self.radio_lp1.reset();
        self.radio_lp2.reset();
        self.radio_mid_peak.reset();
        self.radio_env = 0.0;
        self.echo_l.fill(0.0);
        self.echo_r.fill(0.0);
        self.echo_idx_l = 0;
        self.echo_idx_r = 0;
        self.echo_lp_l = 0.0;
        self.echo_lp_r = 0.0;
        self.echo_hp_l.reset();
        self.echo_hp_r.reset();
        self.reverb_predelay.fill(0.0);
        self.reverb_predelay_idx = 0;
        self.reverb_in_hp.reset();
        for c in &mut self.combs_l {
            c.reset();
        }
        for c in &mut self.combs_r {
            c.reset();
        }
        for a in &mut self.allpass_l {
            a.reset();
        }
        for a in &mut self.allpass_r {
            a.reset();
        }
        self.dist_hp.reset();
        self.dist_pre_mid.reset();
        self.dist_lp.reset();
    }

    /// Memproses sinyal mono `mono_in` ke output stereo `stereo_out` sesuai preset.
    pub fn process_mono_to_stereo(
        &mut self,
        preset: VoicePreset,
        mono_in: &[f32],
        stereo_out: &mut [[f32; 2]],
    ) {
        let n = mono_in.len().min(stereo_out.len());
        match preset {
            VoicePreset::Normal => {
                for i in 0..n {
                    let s = mono_in[i];
                    stereo_out[i] = [s, s];
                }
            }
            VoicePreset::Chipmunk => {
                for i in 0..n {
                    let shifted = self.pitch.process_sample(mono_in[i], 1.44, 22.0);
                    let hp = self.chipmunk_hp.process(shifted);
                    let clear = self.chipmunk_lp.process(self.chipmunk_presence.process(hp));
                    let s = soft_clip(clear * 1.08);
                    stereo_out[i] = [s, s];
                }
            }
            VoicePreset::Berat => {
                for i in 0..n {
                    let shifted = self.pitch.process_sample(mono_in[i], 0.75, 32.0);
                    let clean = self.berat_hp.process(shifted);
                    let body = self.berat_shelf.process(clean);
                    let clear = self.berat_presence.process(body);
                    let s = soft_clip(clear * 1.02);
                    stereo_out[i] = [s, s];
                }
            }
            VoicePreset::Robot => {
                let inc = 68.0 / self.sample_rate as f32;
                for i in 0..n {
                    let x = mono_in[i];
                    self.robot_phase += inc;
                    if self.robot_phase >= 1.0 {
                        self.robot_phase -= 1.0;
                    }
                    let (s1, c1) = (self.robot_phase * TAU).sin_cos();
                    let s2 = 2.0 * s1 * c1;
                    let carrier = s1 * 0.72 + s2 * 0.28;
                    let ring = x * carrier;

                    // Dual resonator harmonik (115 Hz + 230 Hz) + dry consonant bypass (>2.8 kHz)
                    // supaya nada vokal terdengar robotik kuat tetapi ucapan tetap jelas terbaca.
                    let comb_in = x * 0.55 + ring * 0.45;
                    let res = self.robot_comb_lo.process(comb_in) * 0.55
                        + self.robot_comb_hi.process(comb_in) * 0.45;
                    let consonants = self.robot_consonant_hp.process(x);
                    let out = x * 0.16 + ring * 0.34 + res * 0.58 + consonants * 0.42;
                    let s = soft_clip(out * 1.05);
                    stereo_out[i] = [s, s];
                }
            }
            VoicePreset::Radio => {
                for i in 0..n {
                    let x = mono_in[i];
                    let ax = x.abs();
                    let coeff = if ax > self.radio_env {
                        self.radio_attack
                    } else {
                        self.radio_release
                    };
                    self.radio_env += (ax - self.radio_env) * coeff;

                    // Kompresor / AGC cepat ala walkie-talkie agar suara pelan & keras merata.
                    let comp_gain = (1.85 / (1.0 + self.radio_env * 3.2)).clamp(0.55, 1.85);

                    self.radio_rng = self.radio_rng.wrapping_mul(1664525).wrapping_add(1013904223);
                    let noise = ((self.radio_rng >> 16) as i16 as f32) / 32768.0;
                    let static_bed = if self.radio_env > 0.005 {
                        noise * 0.007
                    } else {
                        0.0
                    };

                    let hp = self.radio_hp2.process(self.radio_hp1.process(x * comp_gain + static_bed));
                    let bp = self.radio_lp2.process(self.radio_lp1.process(hp));
                    let crisp = self.radio_mid_peak.process(bp);
                    let sat = (crisp * 1.85).tanh() * 0.78;
                    let s = soft_clip(sat);
                    stereo_out[i] = [s, s];
                }
            }
            VoicePreset::Echo => {
                for i in 0..n {
                    let x = mono_in[i];
                    let tap_l = self.echo_l[self.echo_idx_l];
                    let tap_r = self.echo_r[self.echo_idx_r];

                    // Ping-pong stereo ber-bandpass: pantulan bersih, hangat, dan tidak mendem.
                    let fb_l = self.echo_hp_l.process(tap_l);
                    let fb_r = self.echo_hp_r.process(tap_r);
                    self.echo_lp_l = self.echo_lp_l * 0.42 + fb_l * 0.58;
                    self.echo_lp_r = self.echo_lp_r * 0.42 + fb_r * 0.58;

                    self.echo_l[self.echo_idx_l] = x + self.echo_lp_r * 0.40;
                    self.echo_r[self.echo_idx_r] = x * 0.65 + self.echo_lp_l * 0.40;

                    self.echo_idx_l += 1;
                    if self.echo_idx_l >= self.echo_l.len() {
                        self.echo_idx_l = 0;
                    }
                    self.echo_idx_r += 1;
                    if self.echo_idx_r >= self.echo_r.len() {
                        self.echo_idx_r = 0;
                    }

                    let l = soft_clip(x * 0.90 + tap_l * 0.46);
                    let r = soft_clip(x * 0.90 + tap_r * 0.46);
                    stereo_out[i] = [l, r];
                }
            }
            VoicePreset::Gua => {
                for i in 0..n {
                    let x = mono_in[i];
                    let pre = self.reverb_predelay[self.reverb_predelay_idx];
                    self.reverb_predelay[self.reverb_predelay_idx] = x;
                    self.reverb_predelay_idx += 1;
                    if self.reverb_predelay_idx >= self.reverb_predelay.len() {
                        self.reverb_predelay_idx = 0;
                    }

                    // Potong bass berlebih (<220 Hz) sebelum masuk tangki reverb agar gua megah tapi ucapan jernih.
                    let scaled_in = self.reverb_in_hp.process(pre) * 0.26;
                    let mut wet_l = 0.0f32;
                    let mut wet_r = 0.0f32;
                    for c in &mut self.combs_l {
                        wet_l += c.process(scaled_in);
                    }
                    for c in &mut self.combs_r {
                        wet_r += c.process(scaled_in);
                    }
                    for a in &mut self.allpass_l {
                        wet_l = a.process(wet_l);
                    }
                    for a in &mut self.allpass_r {
                        wet_r = a.process(wet_r);
                    }

                    let l = soft_clip(x * 0.84 + wet_l * 0.44);
                    let r = soft_clip(x * 0.84 + wet_r * 0.44);
                    stereo_out[i] = [l, r];
                }
            }
            VoicePreset::Distorsi => {
                let dc_bias = 0.10_f32.tanh();
                for i in 0..n {
                    let clean = self.dist_hp.process(mono_in[i]);
                    let pushed = self.dist_pre_mid.process(clean);
                    let driven = ((pushed * 4.2 + 0.10).tanh() - dc_bias) * 0.72;
                    let cab = self.dist_lp.process(driven);
                    // Campur 18% sinyal bersih ter-HPF agar artikulasi kata tetap jelas di balik overdrive.
                    let mixed = cab * 0.82 + clean * 0.18;
                    let s = soft_clip(mixed);
                    stereo_out[i] = [s, s];
                }
            }
        }
    }
}

/// Interpolasi kubik Hermite (Catmull-Rom) 4-titik pada buffer pangkat-2 untuk menjaga konsonan tajam.
#[inline]
fn read_delay_cubic_pow2(buf: &[f32], write_pos: usize, delay: f32) -> f32 {
    let d_floor = delay as usize;
    let f = delay - d_floor as f32;
    let i0 = write_pos.wrapping_sub(d_floor.saturating_sub(1)) & PITCH_BUF_MASK;
    let i1 = write_pos.wrapping_sub(d_floor) & PITCH_BUF_MASK;
    let i2 = i1.wrapping_sub(1) & PITCH_BUF_MASK;
    let i3 = i2.wrapping_sub(1) & PITCH_BUF_MASK;

    let y0 = buf[i0];
    let y1 = buf[i1];
    let y2 = buf[i2];
    let y3 = buf[i3];

    let c0 = y1;
    let c1 = 0.5 * (y2 - y0);
    let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
    let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
    ((c3 * f + c2) * f + c1) * f + c0
}

/// Pembatas halus tanpa clipping keras agar seluruh preset aman di bawah `+/-1.0` dan bebas `NaN`.
#[inline]
fn soft_clip(x: f32) -> f32 {
    if !x.is_finite() {
        return 0.0;
    }
    let ax = x.abs();
    if ax <= 0.92 {
        x
    } else {
        let excess = ax - 0.92;
        x.signum() * (0.92 + 0.08 * (excess / (0.08 + excess)))
    }
}
