use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};

use rizuka_dsp::{NoiseCancelMode, VoicePreset};

use crate::TARGET_SAMPLE_RATE;
use crate::buffer_mode::BufferMode;
use crate::virtual_out::StereoFrame;

/// Batas maksimum persentase volume khusus input Mic (mendukung boost hingga 150%).
pub const MIC_MAX_VOLUME_PCT: u8 = 150;

/// Batas gain maksimum boost Mic pada 150% (+6 dB), transisi halus C¹ dari 100% (0 dB).
pub const MIC_BOOST_MAX_GAIN: f32 = 2.0;

/// Batas headroom input Aplikasi pada 100% (-3 dB) agar audio musik/game tidak menindih Mic.
pub const APP_MAX_GAIN: f32 = 0.707_945_8;

/// Batas headroom master Soundboard pada 100% (-6 dB) agar klip/lagu keras aman di Discord
/// dan tidak cepat distorsi meski beberapa pad ditumpuk (Overlap).
pub const SOUNDBOARD_MAX_GAIN: f32 = 0.501_187_2;

/// Kurva volume perseptual (taper kuadratik `t²`) untuk rentang 0..=100%:
/// 100% = 0 dB, 50% = -12 dB (terasa setengah keras), 10% = -40 dB (benar-benar pelan).
#[inline]
pub fn perceptual_pct_to_gain(pct: u8) -> f32 {
    let t = pct.min(100) as f32 / 100.0;
    t * t
}

/// Kurva volume khusus Mic: `t²` untuk 0..=100%, lalu naik halus hingga +6 dB (2.0×) pada 150%.
#[inline]
pub fn mic_pct_to_gain(pct: u8) -> f32 {
    let clamped = pct.min(MIC_MAX_VOLUME_PCT);
    if clamped <= 100 {
        perceptual_pct_to_gain(clamped)
    } else {
        let boost_t = (clamped - 100) as f32 / (MIC_MAX_VOLUME_PCT - 100) as f32;
        1.0 + (MIC_BOOST_MAX_GAIN - 1.0) * boost_t
    }
}

/// Kurva volume input Aplikasi: taper perseptual `t²` dengan batas -3 dB pada 100%.
#[inline]
pub fn app_pct_to_gain(pct: u8) -> f32 {
    APP_MAX_GAIN * perceptual_pct_to_gain(pct)
}

/// Kurva volume master Soundboard: taper perseptual `t²` dengan batas -6 dB pada 100%.
#[inline]
pub fn soundboard_pct_to_gain(pct: u8) -> f32 {
    SOUNDBOARD_MAX_GAIN * perceptual_pct_to_gain(pct)
}

/// Parameter mixer 4 slot yang dikirim dari UI ke thread audio secara lock-free.
pub struct MixerParams {
    pub mic_volume_pct: AtomicU8,
    pub mic_muted: AtomicBool,
    pub noise_cancel_mode_code: AtomicU8,
    pub voice_preset_code: AtomicU8,

    pub app_volume_pct: AtomicU8,
    pub app_muted: AtomicBool,

    pub monitor_volume_pct: AtomicU8,
    pub monitor_muted: AtomicBool,
    pub hear_me: AtomicBool,
    pub hear_soundboard: AtomicBool,

    pub virtual_volume_pct: AtomicU8,
    pub virtual_muted: AtomicBool,

    pub soundboard_volume_pct: AtomicU8,
}

impl Default for MixerParams {
    fn default() -> Self {
        Self {
            mic_volume_pct: AtomicU8::new(80),
            mic_muted: AtomicBool::new(false),
            noise_cancel_mode_code: AtomicU8::new(NoiseCancelMode::Mid.as_u8()),
            voice_preset_code: AtomicU8::new(VoicePreset::Normal.as_u8()),

            app_volume_pct: AtomicU8::new(80),
            app_muted: AtomicBool::new(false),

            monitor_volume_pct: AtomicU8::new(100),
            monitor_muted: AtomicBool::new(false),
            hear_me: AtomicBool::new(false),
            hear_soundboard: AtomicBool::new(true),

            virtual_volume_pct: AtomicU8::new(100),
            virtual_muted: AtomicBool::new(false),

            soundboard_volume_pct: AtomicU8::new(75),
        }
    }
}

impl MixerParams {
    #[inline]
    pub fn mic_gain_target(&self) -> f32 {
        if self.mic_muted.load(Ordering::Relaxed) {
            0.0
        } else {
            mic_pct_to_gain(self.mic_volume_pct.load(Ordering::Relaxed))
        }
    }

    #[inline]
    pub fn app_gain_target(&self) -> f32 {
        if self.app_muted.load(Ordering::Relaxed) {
            0.0
        } else {
            app_pct_to_gain(self.app_volume_pct.load(Ordering::Relaxed))
        }
    }

    #[inline]
    pub fn monitor_gain_target(&self) -> f32 {
        if self.monitor_muted.load(Ordering::Relaxed) {
            0.0
        } else {
            perceptual_pct_to_gain(self.monitor_volume_pct.load(Ordering::Relaxed))
        }
    }

    #[inline]
    pub fn virtual_gain_target(&self) -> f32 {
        if self.virtual_muted.load(Ordering::Relaxed) {
            0.0
        } else {
            perceptual_pct_to_gain(self.virtual_volume_pct.load(Ordering::Relaxed))
        }
    }

    #[inline]
    pub fn soundboard_gain_target(&self) -> f32 {
        soundboard_pct_to_gain(self.soundboard_volume_pct.load(Ordering::Relaxed))
    }

    #[inline]
    pub fn noise_cancel_mode(&self) -> NoiseCancelMode {
        NoiseCancelMode::from_u8(self.noise_cancel_mode_code.load(Ordering::Relaxed))
    }

    #[inline]
    pub fn set_noise_cancel_mode(&self, mode: NoiseCancelMode) {
        self.noise_cancel_mode_code
            .store(mode.as_u8(), Ordering::Relaxed);
    }

    #[inline]
    pub fn voice_preset(&self) -> VoicePreset {
        VoicePreset::from_u8(self.voice_preset_code.load(Ordering::Relaxed))
    }

    #[inline]
    pub fn set_voice_preset(&self, preset: VoicePreset) {
        self.voice_preset_code
            .store(preset.as_u8(), Ordering::Relaxed);
    }
}

/// Telemetri lock-free dari seluruh 4 slot untuk dibaca antarmuka.
pub struct EngineTelemetry {
    pub in1_mic_peak_bits: AtomicU32,
    pub in2_app_peak_bits: AtomicU32,
    pub out1_mon_peak_bits: AtomicU32,
    pub out2_virt_peak_bits: AtomicU32,

    pub mic_connected: AtomicBool,
    pub app_connected: AtomicBool,
    pub monitor_connected: AtomicBool,
    pub virtual_connected: AtomicBool,

    /// Penanda bahwa Monitor OUT 1 sedang butuh aliran audio (false = bypass total 0% CPU).
    pub monitor_needs_audio: AtomicBool,
    /// Penanda bahwa Mic Virtual OUT 2 sedang butuh aliran audio (false = tombol Panik aktif).
    pub virtual_needs_audio: AtomicBool,

    pub underrun_count: AtomicU64,
    pub overrun_count: AtomicU64,
    pub ticks_processed: AtomicU64,
    pub buffer_mode_code: AtomicU8,
}

impl Default for EngineTelemetry {
    fn default() -> Self {
        Self {
            in1_mic_peak_bits: AtomicU32::new(0),
            in2_app_peak_bits: AtomicU32::new(0),
            out1_mon_peak_bits: AtomicU32::new(0),
            out2_virt_peak_bits: AtomicU32::new(0),

            mic_connected: AtomicBool::new(false),
            app_connected: AtomicBool::new(false),
            monitor_connected: AtomicBool::new(false),
            virtual_connected: AtomicBool::new(false),

            monitor_needs_audio: AtomicBool::new(false),
            virtual_needs_audio: AtomicBool::new(true),

            underrun_count: AtomicU64::new(0),
            overrun_count: AtomicU64::new(0),
            ticks_processed: AtomicU64::new(0),
            buffer_mode_code: AtomicU8::new(1), // Balanced
        }
    }
}

impl EngineTelemetry {
    pub fn in1_mic_peak(&self) -> f32 {
        f32::from_bits(self.in1_mic_peak_bits.load(Ordering::Relaxed))
    }

    pub fn in2_app_peak(&self) -> f32 {
        f32::from_bits(self.in2_app_peak_bits.load(Ordering::Relaxed))
    }

    pub fn out1_mon_peak(&self) -> f32 {
        f32::from_bits(self.out1_mon_peak_bits.load(Ordering::Relaxed))
    }

    pub fn out2_virt_peak(&self) -> f32 {
        f32::from_bits(self.out2_virt_peak_bits.load(Ordering::Relaxed))
    }

    pub fn set_buffer_mode(&self, mode: BufferMode) {
        let code = match mode {
            BufferMode::LowLatency => 0,
            BufferMode::Balanced => 1,
            BufferMode::PotatoSafe => 2,
        };
        self.buffer_mode_code.store(code, Ordering::Relaxed);
    }
}

/// Penghalus perubahan volume/mute agar transisi bebas dari bunyi "klik".
#[derive(Copy, Clone, Debug)]
pub struct SmoothedGain {
    current: f32,
    coeff: f32,
}

impl SmoothedGain {
    pub fn new(initial: f32, sample_rate: u32) -> Self {
        // Waktu ramp ~5 ms (konstanta waktu 1-pole).
        let tau_samples = (sample_rate as f32 * 0.0018).max(1.0);
        let coeff = 1.0 - (-1.0 / tau_samples).exp();
        Self {
            current: initial,
            coeff,
        }
    }

    #[inline]
    pub fn is_silent(&self, target: f32) -> bool {
        self.current < 1e-5 && target < 1e-5
    }

    #[inline]
    pub fn next(&mut self, target: f32) -> f32 {
        if (target - self.current).abs() < 1e-5 {
            self.current = target;
        } else {
            self.current += (target - self.current) * self.coeff;
        }
        self.current
    }

    #[inline]
    pub fn snap_zero_if_silent(&mut self, target: f32) {
        if target < 1e-5 && self.current < 1e-5 {
            self.current = 0.0;
        }
    }
}

/// Status jalur yang aktif setelah memproses 1 blok mixer.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct MixerRouteState {
    pub out1_active: bool,
    pub out2_active: bool,
}

/// Pemroses mixer 4-slot sesuai tabel routing tetap Rizuka:
/// - IN 1 (Mic) -> OUT 1 (jika "Dengar suaraku" aktif) & OUT 2 (selalu)
/// - IN 2 (Aplikasi) -> OUT 2 (selalu; TIDAK PERNAH ke OUT 1)
/// - Soundboard -> OUT 1 (jika "Dengar soundboard" aktif) & OUT 2 (selalu)
pub struct MixerProcessor {
    mic_gain: SmoothedGain,
    app_gain: SmoothedGain,
    sb_gain: SmoothedGain,
    mon_gain: SmoothedGain,
    virt_gain: SmoothedGain,
    hear_me_gain: SmoothedGain,
    hear_sb_gain: SmoothedGain,
}

impl MixerProcessor {
    pub fn new(params: &MixerParams) -> Self {
        let sr = TARGET_SAMPLE_RATE;
        Self {
            mic_gain: SmoothedGain::new(params.mic_gain_target(), sr),
            app_gain: SmoothedGain::new(params.app_gain_target(), sr),
            sb_gain: SmoothedGain::new(params.soundboard_gain_target(), sr),
            mon_gain: SmoothedGain::new(params.monitor_gain_target(), sr),
            virt_gain: SmoothedGain::new(params.virtual_gain_target(), sr),
            hear_me_gain: SmoothedGain::new(bool_to_f32(params.hear_me.load(Ordering::Relaxed)), sr),
            hear_sb_gain: SmoothedGain::new(
                bool_to_f32(params.hear_soundboard.load(Ordering::Relaxed)),
                sr,
            ),
        }
    }

    /// Memproses 1 blok frame audio (tanpa alokasi memori sama sekali).
    #[allow(clippy::too_many_arguments)]
    pub fn process_block(
        &mut self,
        params: &MixerParams,
        telemetry: &EngineTelemetry,
        mic_in: Option<&[StereoFrame]>,
        app_in: Option<&[StereoFrame]>,
        sb_in: Option<&[StereoFrame]>,
        out1_mon: &mut [StereoFrame],
        out2_virt: &mut [StereoFrame],
    ) -> MixerRouteState {
        let n = out1_mon.len().min(out2_virt.len());

        let mic_target = params.mic_gain_target();
        let app_target = params.app_gain_target();
        let sb_target = params.soundboard_gain_target();
        let mon_target = params.monitor_gain_target();
        let virt_target = params.virtual_gain_target();
        let hear_me_target = bool_to_f32(params.hear_me.load(Ordering::Relaxed));
        let hear_sb_target = bool_to_f32(params.hear_soundboard.load(Ordering::Relaxed));

        let mic_active = mic_in.is_some() && !self.mic_gain.is_silent(mic_target);
        let app_active = app_in.is_some() && !self.app_gain.is_silent(app_target);
        let sb_active = sb_in.is_some() && !self.sb_gain.is_silent(sb_target);

        let mon_active = !self.mon_gain.is_silent(mon_target)
            && (!self.hear_me_gain.is_silent(hear_me_target)
                || !self.hear_sb_gain.is_silent(hear_sb_target));
        let virt_active = !self.virt_gain.is_silent(virt_target);

        // Jika slot dibypass, tetap pastikan gain diam dan meter nol tanpa loop berat.
        if !mic_active {
            self.mic_gain.snap_zero_if_silent(mic_target);
            telemetry
                .in1_mic_peak_bits
                .store(0.0f32.to_bits(), Ordering::Relaxed);
        }
        if !app_active {
            self.app_gain.snap_zero_if_silent(app_target);
            telemetry
                .in2_app_peak_bits
                .store(0.0f32.to_bits(), Ordering::Relaxed);
        }
        if !sb_active {
            self.sb_gain.snap_zero_if_silent(sb_target);
        }
        if !mon_active {
            self.mon_gain.snap_zero_if_silent(mon_target);
            self.hear_me_gain.snap_zero_if_silent(hear_me_target);
            self.hear_sb_gain.snap_zero_if_silent(hear_sb_target);
            out1_mon[..n].fill(StereoFrame::default());
            telemetry
                .out1_mon_peak_bits
                .store(0.0f32.to_bits(), Ordering::Relaxed);
        }
        if !virt_active {
            self.virt_gain.snap_zero_if_silent(virt_target);
            out2_virt[..n].fill(StereoFrame::default());
            telemetry
                .out2_virt_peak_bits
                .store(0.0f32.to_bits(), Ordering::Relaxed);
        }

        telemetry
            .monitor_needs_audio
            .store(mon_active, Ordering::Relaxed);
        telemetry
            .virtual_needs_audio
            .store(virt_active, Ordering::Relaxed);

        if !mon_active && !virt_active {
            return MixerRouteState {
                out1_active: false,
                out2_active: false,
            };
        }

        let mic_slice = mic_in.filter(|_| mic_active);
        let app_slice = app_in.filter(|_| app_active);
        let sb_slice = sb_in.filter(|_| sb_active);

        let mut in1_peak = 0.0f32;
        let mut in2_peak = 0.0f32;
        let mut out1_peak = 0.0f32;
        let mut out2_peak = 0.0f32;

        for i in 0..n {
            let mic = if let Some(src) = mic_slice {
                let g = self.mic_gain.next(mic_target);
                let f = src[i];
                let s = StereoFrame {
                    l: f.l * g,
                    r: f.r * g,
                };
                in1_peak = in1_peak.max(s.l.abs()).max(s.r.abs());
                s
            } else {
                StereoFrame::default()
            };

            let app = if let Some(src) = app_slice {
                let g = self.app_gain.next(app_target);
                let f = src[i];
                let s = StereoFrame {
                    l: f.l * g,
                    r: f.r * g,
                };
                in2_peak = in2_peak.max(s.l.abs()).max(s.r.abs());
                s
            } else {
                StereoFrame::default()
            };

            let sb = if let Some(src) = sb_slice {
                let g = self.sb_gain.next(sb_target);
                let f = src[i];
                StereoFrame {
                    l: f.l * g,
                    r: f.r * g,
                }
            } else {
                StereoFrame::default()
            };

            if mon_active {
                let g_mon = self.mon_gain.next(mon_target);
                let g_me = self.hear_me_gain.next(hear_me_target);
                let g_sb = self.hear_sb_gain.next(hear_sb_target);
                // ATURAN TETAP: IN 2 (app) TIDAK PERNAH masuk ke Monitor (OUT 1).
                let l = soft_limit((mic.l * g_me + sb.l * g_sb) * g_mon);
                let r = soft_limit((mic.r * g_me + sb.r * g_sb) * g_mon);
                out1_mon[i] = StereoFrame { l, r };
                out1_peak = out1_peak.max(l.abs()).max(r.abs());
            }

            if virt_active {
                let g_virt = self.virt_gain.next(virt_target);
                let l = soft_limit((mic.l + app.l + sb.l) * g_virt);
                let r = soft_limit((mic.r + app.r + sb.r) * g_virt);
                out2_virt[i] = StereoFrame { l, r };
                out2_peak = out2_peak.max(l.abs()).max(r.abs());
            }
        }

        if mic_active {
            telemetry
                .in1_mic_peak_bits
                .store(in1_peak.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        }
        if app_active {
            telemetry
                .in2_app_peak_bits
                .store(in2_peak.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        }
        if mon_active {
            telemetry
                .out1_mon_peak_bits
                .store(out1_peak.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        }
        if virt_active {
            telemetry
                .out2_virt_peak_bits
                .store(out2_peak.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        }

        MixerRouteState {
            out1_active: mon_active,
            out2_active: virt_active,
        }
    }
}

#[inline]
fn bool_to_f32(v: bool) -> f32 {
    if v { 1.0 } else { 0.0 }
}

/// Pembatas halus agar campuran sinyal keras tidak memotong kasar di atas +/-1.0
/// sekaligus melindungi output dari sampel non-finite (`NaN`/`Inf`).
#[inline]
fn soft_limit(x: f32) -> f32 {
    if !x.is_finite() {
        return 0.0;
    }
    let ax = x.abs();
    if ax <= 0.95 {
        x
    } else {
        let excess = ax - 0.95;
        let compressed = 0.95 + 0.05 * (excess / (0.05 + excess));
        x.signum() * compressed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_const(len: usize, val: f32) -> Vec<StereoFrame> {
        vec![StereoFrame { l: val, r: val }; len]
    }

    #[test]
    fn routing_table_never_sends_app_to_monitor() {
        let params = MixerParams::default();
        params.mic_volume_pct.store(100, Ordering::Relaxed);
        params.app_volume_pct.store(100, Ordering::Relaxed);
        params.hear_me.store(false, Ordering::Relaxed);
        params.hear_soundboard.store(true, Ordering::Relaxed);

        let telemetry = EngineTelemetry::default();
        let mut mixer = MixerProcessor::new(&params);

        let n = 512;
        let mic = make_const(n, 0.2);
        let app = make_const(n, 0.5);
        let mut out1 = vec![StereoFrame::default(); n];
        let mut out2 = vec![StereoFrame::default(); n];

        mixer.process_block(
            &params,
            &telemetry,
            Some(&mic),
            Some(&app),
            None,
            &mut out1,
            &mut out2,
        );

        // Monitor tidak boleh mendengar App maupun Mic (karena hear_me = false dan sb = None).
        for f in &out1 {
            assert_eq!(f.l, 0.0);
            assert_eq!(f.r, 0.0);
        }
        // Mic Virtual menerima Mic (0 dB) + App (-3 dB headroom).
        let expected = 0.2 + 0.5 * APP_MAX_GAIN;
        let last = out2[n - 1];
        assert!((last.l - expected).abs() < 1e-4, "expected {expected}, got {}", last.l);
    }

    #[test]
    fn hear_me_and_soundboard_toggles_control_monitor_only() {
        let params = MixerParams::default();
        params.mic_volume_pct.store(100, Ordering::Relaxed);
        params.soundboard_volume_pct.store(100, Ordering::Relaxed);
        params.hear_me.store(true, Ordering::Relaxed);
        params.hear_soundboard.store(true, Ordering::Relaxed);

        let telemetry = EngineTelemetry::default();
        let mut mixer = MixerProcessor::new(&params);

        let n = 1024;
        let mic = make_const(n, 0.3);
        let sb = make_const(n, 0.4);
        let mut out1 = vec![StereoFrame::default(); n];
        let mut out2 = vec![StereoFrame::default(); n];

        mixer.process_block(
            &params,
            &telemetry,
            Some(&mic),
            None,
            Some(&sb),
            &mut out1,
            &mut out2,
        );

        let expected_both = 0.3 + 0.4 * SOUNDBOARD_MAX_GAIN;
        assert!((out1[n - 1].l - expected_both).abs() < 1e-3);
        assert!((out2[n - 1].l - expected_both).abs() < 1e-3);

        // Matikan "Dengar soundboard", OUT 1 hanya mendengar mic, OUT 2 tetap keduanya.
        params.hear_soundboard.store(false, Ordering::Relaxed);
        mixer.process_block(
            &params,
            &telemetry,
            Some(&mic),
            None,
            Some(&sb),
            &mut out1,
            &mut out2,
        );
        assert!((out1[n - 1].l - 0.3).abs() < 1e-3);
        assert!((out2[n - 1].l - expected_both).abs() < 1e-3);
    }

    #[test]
    fn panic_mute_silences_virtual_without_muting_monitor() {
        let params = MixerParams::default();
        params.mic_volume_pct.store(100, Ordering::Relaxed);
        params.hear_me.store(true, Ordering::Relaxed);

        let telemetry = EngineTelemetry::default();
        let mut mixer = MixerProcessor::new(&params);
        let n = 1024;
        let mic = make_const(n, 0.4);
        let mut out1 = vec![StereoFrame::default(); n];
        let mut out2 = vec![StereoFrame::default(); n];

        params.virtual_muted.store(true, Ordering::Relaxed);
        for _ in 0..4 {
            mixer.process_block(
                &params,
                &telemetry,
                Some(&mic),
                None,
                None,
                &mut out1,
                &mut out2,
            );
        }

        assert!(out1[n - 1].l > 0.39);
        assert_eq!(out2[n - 1].l, 0.0);
        assert_eq!(telemetry.out2_virt_peak(), 0.0);
    }

    #[test]
    fn volume_change_ramps_smoothly_without_clicks() {
        let params = MixerParams::default();
        params.mic_volume_pct.store(100, Ordering::Relaxed);
        params.hear_me.store(true, Ordering::Relaxed);
        let telemetry = EngineTelemetry::default();
        let mut mixer = MixerProcessor::new(&params);

        let n = 512;
        let mic = make_const(n, 0.8);
        let mut out1 = vec![StereoFrame::default(); n];
        let mut out2 = vec![StereoFrame::default(); n];

        // Ubah mendadak ke mute.
        params.mic_muted.store(true, Ordering::Relaxed);
        mixer.process_block(
            &params,
            &telemetry,
            Some(&mic),
            None,
            None,
            &mut out1,
            &mut out2,
        );

        // Pastikan tidak langsung melompat dari 0.8 ke 0.0 dalam 1 sampel.
        for pair in out2.windows(2) {
            let delta = (pair[1].l - pair[0].l).abs();
            assert!(delta < 0.02, "lonjakan terlalu besar: {delta}");
        }
        assert!(out2[0].l > 0.7 && out2[n - 1].l < 0.05);
    }

    #[test]
    fn mic_boost_up_to_150_percent_amplifies_and_soft_limits() {
        let params = MixerParams::default();
        params.mic_volume_pct.store(150, Ordering::Relaxed);
        params.virtual_volume_pct.store(100, Ordering::Relaxed);

        let telemetry = EngineTelemetry::default();
        let mut mixer = MixerProcessor::new(&params);

        let n = 256;
        let mic_quiet = make_const(n, 0.4);
        let mut out1 = vec![StereoFrame::default(); n];
        let mut out2 = vec![StereoFrame::default(); n];
        mixer.process_block(
            &params,
            &telemetry,
            Some(&mic_quiet),
            None,
            None,
            &mut out1,
            &mut out2,
        );
        assert!(
            (out2[n - 1].l - 0.8).abs() < 1e-3,
            "150% (+6 dB = 2.0x) dari 0.4 harus menghasilkan ~0.8, dapat {}",
            out2[n - 1].l
        );

        let mic_loud = make_const(n, 0.9);
        mixer.process_block(
            &params,
            &telemetry,
            Some(&mic_loud),
            None,
            None,
            &mut out1,
            &mut out2,
        );
        assert!(
            out2[n - 1].l > 0.95 && out2[n - 1].l < 1.0,
            "sinyal boost keras harus ditahan halus di bawah 1.0, dapat {}",
            out2[n - 1].l
        );
    }

    #[test]
    fn perceptual_volume_calibration_matches_slot_limits() {
        // 0% selalu senyap mutlak di semua slot.
        assert_eq!(mic_pct_to_gain(0), 0.0);
        assert_eq!(app_pct_to_gain(0), 0.0);
        assert_eq!(soundboard_pct_to_gain(0), 0.0);
        assert_eq!(perceptual_pct_to_gain(0), 0.0);

        // 100% mengikuti batas headroom masing-masing slot.
        assert!((mic_pct_to_gain(100) - 1.0).abs() < 1e-5);
        assert!((mic_pct_to_gain(150) - 2.0).abs() < 1e-5);
        assert!((mic_pct_to_gain(255) - 2.0).abs() < 1e-5);
        assert!((app_pct_to_gain(100) - APP_MAX_GAIN).abs() < 1e-5);
        assert!((soundboard_pct_to_gain(100) - SOUNDBOARD_MAX_GAIN).abs() < 1e-5);
        assert!((perceptual_pct_to_gain(100) - 1.0).abs() < 1e-5);

        // 10% pada soundboard harus benar-benar pelan (~-46 dB = ~0.005, bukan -20 dB = 0.1).
        let sb_10 = soundboard_pct_to_gain(10);
        assert!(
            sb_10 > 0.004 && sb_10 < 0.006,
            "10% soundboard harus ~0.005 (-46 dB), dapat {sb_10}"
        );

        // 50% terasa setengah keras (-12 dB untuk unity, -18 dB untuk soundboard).
        assert!((perceptual_pct_to_gain(50) - 0.25).abs() < 1e-5);
        assert!((soundboard_pct_to_gain(50) - 0.25 * SOUNDBOARD_MAX_GAIN).abs() < 1e-5);
    }
}
