use wasapi::SharedModeEnginePeriod;

/// Mode ukuran penyangga (buffer) untuk menyeimbangkan kelambatan suara (delay)
/// dan ketahanan terhadap putus-putus pada komputer dengan spek rendah.
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq)]
pub enum BufferMode {
    /// Jeda paling singkat (cocok untuk PC cepat).
    LowLatency,
    /// Seimbang antara jeda singkat (< 30 ms) dan kestabilan (bawaan).
    #[default]
    Balanced,
    /// Penyangga lebih longgar agar aman dari kresek di laptop/PC lama.
    PotatoSafe,
}

impl BufferMode {
    pub const ALL: [BufferMode; 3] = [
        BufferMode::LowLatency,
        BufferMode::Balanced,
        BufferMode::PotatoSafe,
    ];

    /// Nama ramah untuk ditampilkan di antarmuka pengguna.
    pub fn display_name(self) -> &'static str {
        match self {
            BufferMode::LowLatency => "Low Latency",
            BufferMode::Balanced => "Balanced",
            BufferMode::PotatoSafe => "Aman untuk PC Kentang",
        }
    }

    /// Interval kerja utama mesin mixer dalam milidetik.
    pub fn mixer_tick_ms(self) -> u32 {
        match self {
            BufferMode::LowLatency => 2,
            BufferMode::Balanced => 3,
            BufferMode::PotatoSafe => 8,
        }
    }

    /// Target keterisian antrean ring buffer jalur render (ms).
    pub fn ring_target_ms(self) -> u32 {
        match self {
            BufferMode::LowLatency => 4,
            BufferMode::Balanced => 6,
            BufferMode::PotatoSafe => 16,
        }
    }

    /// Target keterisian antrean ring buffer jalur capture USB/Loopback (ms).
    /// Otomatis menyesuaikan dengan periode paket hardware agar tetap stabil & rendah jeda.
    pub fn capture_ring_target_ms(self) -> u32 {
        match self {
            BufferMode::LowLatency => 5,
            BufferMode::Balanced => 8,
            BufferMode::PotatoSafe => 20,
        }
    }

    /// Durasi buffer minimal WASAPI (ms) untuk jalur fallback `IAudioClient`.
    pub fn wasapi_buffer_ms(self) -> u32 {
        match self {
            BufferMode::LowLatency => 4,
            BufferMode::Balanced => 6,
            BufferMode::PotatoSafe => 20,
        }
    }

    /// Memilih periode frame optimal `IAudioClient3` (kelipatan `fundamental`, dalam `min..=max`).
    pub fn choose_shared_engine_period(
        self,
        periods: SharedModeEnginePeriod,
        sample_rate: u32,
    ) -> u32 {
        let min_p = periods.min.max(1);
        let max_p = periods.max.max(min_p);
        let def_p = periods.default.clamp(min_p, max_p);
        let fund = periods.fundamental.max(1);

        let desired = match self {
            BufferMode::LowLatency => min_p,
            BufferMode::Balanced => {
                // Target ~5 ms pada Balanced (memotong periode 10 ms bawaan Windows jadi setengah)
                let target_5ms = ((sample_rate.max(8_000) as u64 * 5) / 1000) as u32;
                target_5ms.clamp(min_p, def_p)
            }
            BufferMode::PotatoSafe => def_p,
        };

        let aligned = desired.div_ceil(fund).saturating_mul(fund);
        aligned.clamp(min_p, max_p)
    }

    /// Menghitung target cadangan ring buffer (frame) yang aman terhadap pola sawtooth paket
    /// hardware (`period_frames`) tanpa menambah jeda berlebih.
    pub fn adaptive_ring_frames(
        self,
        is_capture: bool,
        period_frames: u32,
        sample_rate: u32,
    ) -> usize {
        let base_ms = if is_capture {
            self.capture_ring_target_ms()
        } else {
            self.ring_target_ms()
        };
        let base_frames = ((sample_rate as usize * base_ms as usize) / 1000).max(144);
        let tick_frames = ((sample_rate as usize * self.mixer_tick_ms() as usize) / 1000).max(96);
        let hw_period = period_frames as usize;

        if is_capture {
            // Jalur capture berbentuk sawtooth selebar `hw_period`, jadi jaga minimal ~85% periode + 1 tick.
            let min_safe = (hw_period * 85) / 100 + tick_frames / 2;
            base_frames.max(min_safe)
        } else {
            // Jalur render cukup menjaga minimal 70% periode + setengah tick mixer agar 0 underrun.
            let min_safe = (hw_period * 70) / 100 + tick_frames / 2;
            base_frames.max(min_safe)
        }
    }

    /// Berpindah ke mode berikutnya (berguna untuk tombol pengalih).
    pub fn next(self) -> Self {
        match self {
            BufferMode::LowLatency => BufferMode::Balanced,
            BufferMode::Balanced => BufferMode::PotatoSafe,
            BufferMode::PotatoSafe => BufferMode::LowLatency,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_engine_period_respects_alignment_and_bounds() {
        let p = SharedModeEnginePeriod {
            default: 480,
            fundamental: 48,
            min: 144,
            max: 480,
        };
        assert_eq!(BufferMode::LowLatency.choose_shared_engine_period(p, 48_000), 144);
        assert_eq!(BufferMode::Balanced.choose_shared_engine_period(p, 48_000), 240);
        assert_eq!(BufferMode::PotatoSafe.choose_shared_engine_period(p, 48_000), 480);
    }
}
