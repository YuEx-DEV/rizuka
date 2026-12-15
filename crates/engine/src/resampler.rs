use audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Adjustable, Async, FixedAsync, PolynomialDegree, Resampler, Resizable};

use crate::virtual_out::StereoFrame;

/// Hasil penarikan sampel dari [`AdaptiveRingResampler`].
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum PullStatus {
    /// Berhasil menghasilkan seluruh frame yang diminta.
    Ok,
    /// Antrean sedang diisi awal (priming) setelah start/reconnect, output diisi diam.
    Priming,
    /// Antrean sempat kosong (underrun) sebanyak `usize` frame, output diluruhkan ke diam.
    Underrun(usize),
    /// Antrean terlalu menumpuk sehingga `usize` frame lama dibuang untuk menjaga jeda.
    OverrunDropped(usize),
}

/// Resampler adaptif berbasis `rubato` untuk mengonversi laju sampel dan mengkompensasi
/// perbedaan detak jam (*clock drift*) antar perangkat audio secara real-time tanpa alokasi.
pub struct AdaptiveRingResampler {
    resampler: Async<f32>,
    max_chunk_frames: usize,
    target_fill_frames: usize,
    prime_threshold_frames: usize,
    max_fill_frames: usize,
    in_buf: Vec<f32>,
    out_buf: Vec<f32>,
    primed: bool,
    ema_fill: f64,
    integral: f64,
    last_sample: StereoFrame,
    fade_in_pos: usize,
}

const MICRO_FADE_FRAMES: usize = 32;

impl AdaptiveRingResampler {
    /// Membuat [`AdaptiveRingResampler`] baru dengan seluruh buffer dialokasikan sekali di awal.
    pub fn new(
        input_rate: u32,
        output_rate: u32,
        max_chunk_frames: usize,
        target_fill_frames: usize,
    ) -> Self {
        let safe_max_chunk = max_chunk_frames.max(64);
        let base_ratio = output_rate.max(8_000) as f64 / input_rate.max(8_000) as f64;
        let max_relative_ratio = 1.02;

        let resampler = Async::<f32>::new_poly(
            base_ratio,
            max_relative_ratio,
            PolynomialDegree::Cubic,
            safe_max_chunk,
            2,
            FixedAsync::Output,
        )
        .expect("parameter resampler valid");

        let max_in_frames = resampler.input_frames_max().max(safe_max_chunk * 2) + 32;
        let target = target_fill_frames.max(144);
        let prime_threshold = target;
        let max_fill = (target * 3).max(target + safe_max_chunk * 2);

        Self {
            resampler,
            max_chunk_frames: safe_max_chunk,
            target_fill_frames: target,
            prime_threshold_frames: prime_threshold,
            max_fill_frames: max_fill,
            in_buf: vec![0.0f32; max_in_frames * 2],
            out_buf: vec![0.0f32; safe_max_chunk * 2],
            primed: false,
            ema_fill: target as f64,
            integral: 0.0,
            last_sample: StereoFrame::default(),
            fade_in_pos: 0,
        }
    }

    /// Mengembalikan rasio resample relatif aktif (sekitar `1.0` bila jam sinkron).
    pub fn current_ratio(&self) -> f64 {
        self.resampler.resample_ratio()
    }

    /// Mengatur ulang status internal (dipanggil saat stream berhenti/reconnect/bypass).
    pub fn reset(&mut self) {
        self.resampler.reset();
        self.primed = false;
        self.ema_fill = self.target_fill_frames as f64;
        self.integral = 0.0;
        self.last_sample = StereoFrame::default();
        self.fade_in_pos = 0;
    }

    /// Menarik tepat `out.len()` frame dari `consumer` dengan penyesuaian clock drift otomatis.
    /// Tidak melakukan alokasi memori sama sekali.
    pub fn pull_frames(
        &mut self,
        consumer: &mut rtrb::Consumer<StereoFrame>,
        out: &mut [StereoFrame],
    ) -> PullStatus {
        if out.is_empty() {
            return PullStatus::Ok;
        }

        let avail_initial = consumer.slots();
        if !self.primed {
            let needed_prime = self.prime_threshold_frames.max(out.len());
            if avail_initial < needed_prime {
                out.fill(StereoFrame::default());
                return PullStatus::Priming;
            }
            if avail_initial > self.max_fill_frames {
                let drop_n = avail_initial - self.target_fill_frames;
                if let Ok(chunk) = consumer.read_chunk(drop_n) {
                    chunk.commit_all();
                }
            }
            self.primed = true;
            self.ema_fill = consumer.slots() as f64;
            self.fade_in_pos = 0;
        }

        let mut overrun_dropped = 0usize;
        let avail_now = consumer.slots();
        if avail_now > self.max_fill_frames {
            let drop_n = avail_now - self.target_fill_frames;
            if let Ok(chunk) = consumer.read_chunk(drop_n) {
                chunk.commit_all();
                overrun_dropped = drop_n;
                self.ema_fill = consumer.slots() as f64;
                self.integral = 0.0;
            }
        }

        let mut offset = 0usize;
        while offset < out.len() {
            let sub_len = (out.len() - offset).min(self.max_chunk_frames);
            if self.resampler.set_chunk_size(sub_len).is_err() {
                fade_to_silence(&mut out[offset..], self.last_sample);
                self.last_sample = StereoFrame::default();
                return PullStatus::Underrun(out.len() - offset);
            }

            let needed_in = self.resampler.input_frames_next();
            let avail = consumer.slots();
            if avail < needed_in {
                self.primed = false;
                self.integral *= 0.5;
                self.fade_in_pos = 0;
                fade_to_silence(&mut out[offset..], self.last_sample);
                self.last_sample = StereoFrame::default();
                return PullStatus::Underrun(needed_in - avail);
            }

            if needed_in * 2 > self.in_buf.len() {
                self.primed = false;
                fade_to_silence(&mut out[offset..], self.last_sample);
                self.last_sample = StereoFrame::default();
                return PullStatus::Underrun(needed_in);
            }

            if let Ok(chunk) = consumer.read_chunk(needed_in) {
                let (a, b) = chunk.as_slices();
                let mut idx = 0usize;
                for frame in a.iter().chain(b.iter()) {
                    self.in_buf[idx] = frame.l;
                    self.in_buf[idx + 1] = frame.r;
                    idx += 2;
                }
                chunk.commit_all();
            }

            let in_adapter = match InterleavedSlice::new(&self.in_buf[..needed_in * 2], 2, needed_in)
            {
                Ok(a) => a,
                Err(_) => {
                    fade_to_silence(&mut out[offset..], self.last_sample);
                    return PullStatus::Underrun(sub_len);
                }
            };
            let mut out_adapter =
                match InterleavedSlice::new_mut(&mut self.out_buf[..sub_len * 2], 2, sub_len) {
                    Ok(a) => a,
                    Err(_) => {
                        fade_to_silence(&mut out[offset..], self.last_sample);
                        return PullStatus::Underrun(sub_len);
                    }
                };

            if self
                .resampler
                .process_into_buffer(&in_adapter, &mut out_adapter, None)
                .is_err()
            {
                fade_to_silence(&mut out[offset..], self.last_sample);
                return PullStatus::Underrun(sub_len);
            }

            for i in 0..sub_len {
                let mut l = self.out_buf[i * 2];
                let mut r = self.out_buf[i * 2 + 1];
                if self.fade_in_pos < MICRO_FADE_FRAMES {
                    let g = (self.fade_in_pos + 1) as f32 / MICRO_FADE_FRAMES as f32;
                    l *= g;
                    r *= g;
                    self.fade_in_pos += 1;
                }
                let frame = StereoFrame { l, r };
                out[offset + i] = frame;
                self.last_sample = frame;
            }
            offset += sub_len;
        }

        // Pengendali PI untuk mengunci cadangan antrean sesudah membaca (fill_after)
        // tetap di target_fill_frames dengan koreksi halus bebas goyang nada (max +/-1500 ppm).
        let fill_after = consumer.slots() as f64;
        self.ema_fill = self.ema_fill * 0.93 + fill_after * 0.07;
        let err = self.ema_fill - self.target_fill_frames as f64;
        self.integral = (self.integral + err).clamp(-150_000.0, 150_000.0);

        let kp = 3.2e-6;
        let ki = 5.0e-8;
        let rel_ratio = (1.0 - kp * err - ki * self.integral).clamp(0.9985, 1.0015);
        let _ = self.resampler.set_resample_ratio_relative(rel_ratio, true);

        if overrun_dropped > 0 {
            PullStatus::OverrunDropped(overrun_dropped)
        } else {
            PullStatus::Ok
        }
    }
}

#[inline]
fn fade_to_silence(out: &mut [StereoFrame], start: StereoFrame) {
    let fade_len = out.len().min(32);
    for (i, slot) in out.iter_mut().enumerate() {
        if i < fade_len {
            let g = 1.0 - ((i + 1) as f32 / fade_len as f32);
            *slot = StereoFrame {
                l: start.l * g,
                r: start.r * g,
            };
        } else {
            *slot = StereoFrame::default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adaptive_resampler_tracks_positive_and_negative_clock_drift() {
        for drift_ppm in [150.0_f64, -150.0_f64] {
            let chunk_frames = 240usize; // 5 ms pada 48 kHz
            let target_fill = 576usize; // 12 ms
            let (mut prod, mut cons) = rtrb::RingBuffer::<StereoFrame>::new(8192);
            let mut resampler =
                AdaptiveRingResampler::new(48_000, 48_000, chunk_frames * 2, target_fill);

            // Isi awal agar langsung primed.
            for _ in 0..target_fill {
                prod.push(StereoFrame::default()).unwrap();
            }

            let mut out = vec![StereoFrame::default(); chunk_frames];
            let mut prod_acc = 0.0_f64;
            let prod_rate_per_tick = chunk_frames as f64 * (1.0 + drift_ppm * 1e-6);
            let mut phase = 0.0_f64;
            let mut underruns = 0usize;
            let mut overruns = 0usize;

            // Simulasikan 12.000 tick * 5 ms = 1 menit audio real-time.
            for _ in 0..12_000 {
                prod_acc += prod_rate_per_tick;
                let produce_n = prod_acc.floor() as usize;
                prod_acc -= produce_n as f64;
                for _ in 0..produce_n {
                    let s = (phase * std::f64::consts::TAU * 440.0 / 48_000.0).sin() as f32 * 0.25;
                    phase += 1.0;
                    if prod.push(StereoFrame { l: s, r: s }).is_err() {
                        overruns += 1;
                    }
                }

                match resampler.pull_frames(&mut cons, &mut out) {
                    PullStatus::Ok => {}
                    PullStatus::Priming => {}
                    PullStatus::Underrun(_) => underruns += 1,
                    PullStatus::OverrunDropped(_) => overruns += 1,
                }
            }

            let final_fill = cons.slots() as isize;
            let diff = (final_fill - target_fill as isize).abs();
            assert_eq!(underruns, 0, "drift {drift_ppm} ppm memicu underrun");
            assert_eq!(overruns, 0, "drift {drift_ppm} ppm memicu overrun");
            assert!(
                diff < 40,
                "antrean gagal terkunci pada target: final={final_fill}, target={target_fill}"
            );
        }
    }

    #[test]
    fn adaptive_resampler_converts_44100_to_48000() {
        let chunk_frames = 480usize; // 10 ms @ 48kHz
        let target_fill = 1024usize;
        let (mut prod, mut cons) = rtrb::RingBuffer::<StereoFrame>::new(8192);
        let mut resampler =
            AdaptiveRingResampler::new(44_100, 48_000, chunk_frames * 2, target_fill);

        for i in 0..4000 {
            let s = (i as f64 * std::f64::consts::TAU * 1000.0 / 44_100.0).sin() as f32 * 0.5;
            prod.push(StereoFrame { l: s, r: s }).unwrap();
        }

        let mut out = vec![StereoFrame::default(); chunk_frames];
        let status = resampler.pull_frames(&mut cons, &mut out);
        assert_eq!(status, PullStatus::Ok);
        let energy: f32 = out.iter().map(|f| f.l * f.l).sum();
        assert!(energy > 10.0, "output konversi 44.1k->48k terlalu lemah");
    }

    #[test]
    fn balanced_mode_end_to_end_ring_delay_under_25ms_with_zero_underrun() {
        // Simulasikan paket capture 10 ms (480 frame), mixer tick 4 ms (192 frame),
        // target ring capture 10 ms (480 frame) & render 8 ms (384 frame) + paket render 10 ms.
        let cap_target_fill = 480usize; // 10 ms @ 48kHz
        let out_target_fill = 384usize; // 8 ms @ 48kHz
        let (mut cap_tx, mut cap_rx) = rtrb::RingBuffer::<StereoFrame>::new(8192);
        let (mut out_tx, mut out_rx) = rtrb::RingBuffer::<StereoFrame>::new(8192);
        let mut mic_resampler =
            AdaptiveRingResampler::new(48_000, 48_000, 384, cap_target_fill);
        let mut out_resampler =
            AdaptiveRingResampler::new(48_000, 48_000, 960, out_target_fill);

        let mut mix_buf = [StereoFrame::default(); 192];
        let mut render_buf = [StereoFrame::default(); 480];
        let mut underruns = 0usize;
        let mut overruns = 0usize;
        let mut impulse_sent_at: Option<usize> = None;
        let mut impulse_recv_at: Option<usize> = None;

        // Jalankan 5.000 ms (5 detik simulasi pada step 1 ms).
        let mut total_pushed = 0usize;
        let mut total_rendered = 0usize;
        for ms in 1..=5_000 {
            if ms % 10 == 0 {
                for i in 0..480 {
                    let s = if ms == 2_000 && i == 0 {
                        impulse_sent_at = Some(total_pushed);
                        1.0
                    } else {
                        0.0
                    };
                    if cap_tx.push(StereoFrame { l: s, r: s }).is_err() {
                        overruns += 1;
                    }
                    total_pushed += 1;
                }
            }
            if ms % 4 == 0 {
                match mic_resampler.pull_frames(&mut cap_rx, &mut mix_buf) {
                    PullStatus::Underrun(_) => {
                        if ms > 100 {
                            underruns += 1;
                        }
                    }
                    PullStatus::OverrunDropped(_) => overruns += 1,
                    _ => {}
                }
                for f in mix_buf {
                    if out_tx.push(f).is_err() {
                        overruns += 1;
                    }
                }
            }
            if ms % 10 == 0 {
                match out_resampler.pull_frames(&mut out_rx, &mut render_buf) {
                    PullStatus::Underrun(_) => {
                        if ms > 100 {
                            underruns += 1;
                        }
                    }
                    PullStatus::OverrunDropped(_) => overruns += 1,
                    _ => {}
                }
                for (i, f) in render_buf.iter().enumerate() {
                    if impulse_recv_at.is_none() && impulse_sent_at.is_some() && f.l > 0.25 {
                        impulse_recv_at = Some(total_rendered + i);
                    }
                }
                total_rendered += 480;
            }
        }

        assert_eq!(underruns, 0, "Balanced 7ms memicu underrun");
        assert_eq!(overruns, 0, "Balanced 7ms memicu overrun");
        let sent = impulse_sent_at.expect("impuls dikirim");
        let recv = impulse_recv_at.expect("impuls diterima di output");
        let delay_frames = recv.saturating_sub(sent);
        let delay_ms = delay_frames as f64 / 48.0;
        assert!(
            delay_ms < 25.0,
            "Delay pipeline mentah {delay_ms:.2} ms terlalu besar (>= 25 ms)"
        );
    }

    #[test]
    fn micro_fade_in_prevents_hard_click_on_resume() {
        let (mut prod, mut cons) = rtrb::RingBuffer::<StereoFrame>::new(2048);
        let mut resampler = AdaptiveRingResampler::new(48_000, 48_000, 256, 192);
        for _ in 0..400 {
            prod.push(StereoFrame { l: 0.8, r: 0.8 }).unwrap();
        }
        let mut out = vec![StereoFrame::default(); 128];
        assert_eq!(resampler.pull_frames(&mut cons, &mut out), PullStatus::Ok);
        // Sampel pertama harus mulai pelan (micro fade-in) dan naik mulus tanpa lompatan keras.
        assert!(out[0].l.abs() < 0.08, "sampel awal terlalu tajam: {}", out[0].l);
        assert!(out[64].l > 0.7, "sampel pasca fade-in harus pulih penuh: {}", out[64].l);
    }
}
