use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::decode::{SoundClip, StereoSample};

/// Maksimal jumlah suara yang bisa berbunyi bersamaan di soundboard (untuk mencegah distorsi/CPU tinggi).
pub const MAX_ACTIVE_VOICES: usize = 16;

/// Maksimal jumlah pad soundboard yang dapat dimuat sekaligus.
pub const MAX_SOUNDBOARD_SLOTS: usize = 256;

pub const PLAYING_WORDS: usize = MAX_SOUNDBOARD_SLOTS / 64;
const INV_I16_SCALE: f32 = 1.0 / 32767.0;

/// Mode pemutaran per tombol/pad soundboard.
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq)]
pub enum SoundPlayMode {
    /// Jika tombol ditekan lagi saat suara masih berbunyi, hentikan suara tersebut.
    #[default]
    StopIfPlaying,
    /// Boleh ditumpuk berkali-kali setiap tombol ditekan.
    Overlap,
    /// Putar berulang terus-menerus hingga tombol ditekan lagi atau Stop Semua.
    Loop,
}

impl SoundPlayMode {
    pub const fn display_name(self) -> &'static str {
        match self {
            SoundPlayMode::StopIfPlaying => "Stop kalau ditekan lagi",
            SoundPlayMode::Overlap => "Tumpuk",
            SoundPlayMode::Loop => "Loop",
        }
    }

    pub const fn next(self) -> Self {
        match self {
            SoundPlayMode::StopIfPlaying => SoundPlayMode::Overlap,
            SoundPlayMode::Overlap => SoundPlayMode::Loop,
            SoundPlayMode::Loop => SoundPlayMode::StopIfPlaying,
        }
    }
}

/// Pegangan *lock-free* untuk membaca status pad yang sedang berbunyi langsung dari UI
/// tanpa perlu mengunci mutex apa pun.
#[derive(Clone)]
pub struct SoundboardPlayState {
    playing_bits: Arc<[AtomicU64; PLAYING_WORDS]>,
}

impl SoundboardPlayState {
    #[inline]
    pub fn is_slot_playing(&self, slot_id: u32) -> bool {
        let idx = slot_id as usize;
        if idx >= MAX_SOUNDBOARD_SLOTS {
            return false;
        }
        (self.playing_bits[idx / 64].load(Ordering::Relaxed) & (1u64 << (idx % 64))) != 0
    }

    #[inline]
    pub fn any_playing(&self) -> bool {
        self.playing_bits
            .iter()
            .any(|w| w.load(Ordering::Relaxed) != 0)
    }
}

/// Perintah lock-free dari UI / hotkey menuju pemutar soundboard di thread audio.
pub enum SoundCommand {
    UpsertSlot {
        slot_id: u32,
        samples: SoundClip,
        gain: f32,
        mode: SoundPlayMode,
    },
    UpdateSlotParams {
        slot_id: u32,
        gain: f32,
        mode: SoundPlayMode,
    },
    TriggerSlot {
        slot_id: u32,
    },
    StopSlot {
        slot_id: u32,
    },
    StopAll,
    RemoveSlot {
        slot_id: u32,
    },
}

struct RegisteredSlot {
    slot_id: u32,
    samples: SoundClip,
    gain: f32,
    mode: SoundPlayMode,
}

struct ActiveVoice {
    slot_id: u32,
    samples: SoundClip,
    pos: usize,
    gain: f32,
    looping: bool,
    /// Jika `Some((elapsed, total))`, suara sedang diluruhkan ke diam sebelum dihapus.
    fade_out: Option<(usize, usize)>,
}

/// Pengirim perintah & pembersih memori soundboard untuk sisi non-audio (UI / loader).
pub struct SoundboardController {
    cmd_tx: rtrb::Producer<SoundCommand>,
    gc_rx: rtrb::Consumer<SoundClip>,
    play_state: SoundboardPlayState,
}

impl SoundboardController {
    /// Mengosongkan klip lama yang sudah tidak dipakai thread audio (membebaskan RAM di thread non-audio).
    pub fn collect_garbage(&mut self) {
        while let Ok(old_arc) = self.gc_rx.pop() {
            drop(old_arc);
        }
    }

    pub fn send(&mut self, cmd: SoundCommand) -> bool {
        self.collect_garbage();
        self.cmd_tx.push(cmd).is_ok()
    }

    pub fn upsert_slot(
        &mut self,
        slot_id: u32,
        samples: SoundClip,
        gain: f32,
        mode: SoundPlayMode,
    ) -> bool {
        self.send(SoundCommand::UpsertSlot {
            slot_id,
            samples,
            gain,
            mode,
        })
    }

    pub fn update_slot_params(&mut self, slot_id: u32, gain: f32, mode: SoundPlayMode) -> bool {
        self.send(SoundCommand::UpdateSlotParams {
            slot_id,
            gain,
            mode,
        })
    }

    pub fn trigger_slot(&mut self, slot_id: u32) -> bool {
        self.send(SoundCommand::TriggerSlot { slot_id })
    }

    pub fn stop_slot(&mut self, slot_id: u32) -> bool {
        self.send(SoundCommand::StopSlot { slot_id })
    }

    pub fn stop_all(&mut self) -> bool {
        self.send(SoundCommand::StopAll)
    }

    pub fn remove_slot(&mut self, slot_id: u32) -> bool {
        self.send(SoundCommand::RemoveSlot { slot_id })
    }

    /// Mengembalikan pegangan atomic bebas-kunci untuk memantau pad mana yang sedang berbunyi.
    pub fn play_state(&self) -> SoundboardPlayState {
        self.play_state.clone()
    }

    /// Mengecek apakah pad `slot_id` (0..MAX_SOUNDBOARD_SLOTS) sedang berbunyi saat ini.
    pub fn is_slot_playing(&self, slot_id: u32) -> bool {
        self.play_state.is_slot_playing(slot_id)
    }

    pub fn any_playing(&self) -> bool {
        self.play_state.any_playing()
    }
}

/// Mesin playback soundboard real-time (berjalan di dalam thread mixer audio).
/// Zero allocation dan zero deallocation selama loop berjalan.
pub struct SoundboardPlayer {
    cmd_rx: rtrb::Consumer<SoundCommand>,
    gc_tx: rtrb::Producer<SoundClip>,
    playing_bits: Arc<[AtomicU64; PLAYING_WORDS]>,
    slots: Vec<RegisteredSlot>,
    voices: Vec<ActiveVoice>,
    fade_frames: usize,
}

/// Membuat pasangan controller (untuk UI/loader) dan player (untuk audio mixer thread).
pub fn create_soundboard_pair(sample_rate: u32) -> (SoundboardController, SoundboardPlayer) {
    let (cmd_tx, cmd_rx) = rtrb::RingBuffer::<SoundCommand>::new(512);
    let (gc_tx, gc_rx) = rtrb::RingBuffer::<SoundClip>::new(512);
    let playing_bits = Arc::new(std::array::from_fn(|_| AtomicU64::new(0)));

    let controller = SoundboardController {
        cmd_tx,
        gc_rx,
        play_state: SoundboardPlayState {
            playing_bits: Arc::clone(&playing_bits),
        },
    };
    let player = SoundboardPlayer {
        cmd_rx,
        gc_tx,
        playing_bits,
        slots: Vec::with_capacity(MAX_SOUNDBOARD_SLOTS),
        voices: Vec::with_capacity(MAX_ACTIVE_VOICES),
        fade_frames: ((sample_rate as usize * 4) / 1000).max(32),
    };
    (controller, player)
}

impl SoundboardPlayer {
    /// Memproses perintah masuk dan mengisi `out` dengan suara soundboard yang aktif.
    /// Mengembalikan `true` bila ada suara yang terisi, atau `false` jika diam total (bypass CPU).
    pub fn render_block(&mut self, out: &mut [StereoSample]) -> bool {
        while let Ok(cmd) = self.cmd_rx.pop() {
            self.handle_command(cmd);
        }

        if self.voices.is_empty() {
            for w in self.playing_bits.iter() {
                w.store(0, Ordering::Relaxed);
            }
            return false;
        }

        out.fill([0.0, 0.0]);
        let mut active_mask = [0u64; PLAYING_WORDS];

        let mut v_idx = 0usize;
        while v_idx < self.voices.len() {
            let voice = &mut self.voices[v_idx];
            let clip = &voice.samples;
            if clip.is_empty() {
                self.retire_voice(v_idx);
                continue;
            }

            let base_gain = voice.gain * INV_I16_SCALE;
            let mut finished = false;
            for dst in out.iter_mut() {
                if voice.pos >= clip.len() {
                    if voice.looping && voice.fade_out.is_none() {
                        voice.pos = 0;
                    } else {
                        finished = true;
                        break;
                    }
                }

                let mut gain = base_gain;
                if let Some((ref mut elapsed, total)) = voice.fade_out {
                    if *elapsed >= total {
                        finished = true;
                        break;
                    }
                    let env = 1.0 - ((*elapsed + 1) as f32 / total as f32);
                    gain *= env;
                    *elapsed += 1;
                }

                let sample = clip[voice.pos];
                dst[0] += sample[0] as f32 * gain;
                dst[1] += sample[1] as f32 * gain;
                voice.pos += 1;
            }

            if finished {
                self.retire_voice(v_idx);
            } else {
                let sid = voice.slot_id as usize;
                if voice.fade_out.is_none() && sid < MAX_SOUNDBOARD_SLOTS {
                    active_mask[sid / 64] |= 1u64 << (sid % 64);
                }
                v_idx += 1;
            }
        }

        for (dst, bits) in self.playing_bits.iter().zip(active_mask) {
            dst.store(bits, Ordering::Relaxed);
        }
        true
    }

    fn handle_command(&mut self, cmd: SoundCommand) {
        match cmd {
            SoundCommand::UpsertSlot {
                slot_id,
                samples,
                gain,
                mode,
            } => {
                if let Some(existing) = self.slots.iter_mut().find(|s| s.slot_id == slot_id) {
                    let old_arc = std::mem::replace(&mut existing.samples, samples);
                    let _ = self.gc_tx.push(old_arc);
                    existing.gain = gain.clamp(0.0, 2.0);
                    existing.mode = mode;
                } else if self.slots.len() < MAX_SOUNDBOARD_SLOTS {
                    self.slots.push(RegisteredSlot {
                        slot_id,
                        samples,
                        gain: gain.clamp(0.0, 2.0),
                        mode,
                    });
                } else {
                    let _ = self.gc_tx.push(samples);
                }
            }
            SoundCommand::UpdateSlotParams {
                slot_id,
                gain,
                mode,
            } => {
                let g = gain.clamp(0.0, 2.0);
                if let Some(slot) = self.slots.iter_mut().find(|s| s.slot_id == slot_id) {
                    slot.gain = g;
                    slot.mode = mode;
                }
                for voice in &mut self.voices {
                    if voice.slot_id == slot_id {
                        voice.gain = g;
                        voice.looping = mode == SoundPlayMode::Loop;
                    }
                }
            }
            SoundCommand::TriggerSlot { slot_id } => {
                let Some(slot_idx) = self.slots.iter().position(|s| s.slot_id == slot_id) else {
                    return;
                };
                let mode = self.slots[slot_idx].mode;
                let gain = self.slots[slot_idx].gain;
                let samples = Arc::clone(&self.slots[slot_idx].samples);

                if matches!(mode, SoundPlayMode::StopIfPlaying | SoundPlayMode::Loop) {
                    let mut stopped_any = false;
                    for voice in &mut self.voices {
                        if voice.slot_id == slot_id && voice.fade_out.is_none() {
                            voice.fade_out = Some((0, self.fade_frames));
                            voice.looping = false;
                            stopped_any = true;
                        }
                    }
                    if stopped_any {
                        return;
                    }
                }

                if self.voices.len() >= MAX_ACTIVE_VOICES {
                    // Hentikan suara tertua bila batas polyphony tercapai.
                    self.retire_voice(0);
                }
                self.voices.push(ActiveVoice {
                    slot_id,
                    samples,
                    pos: 0,
                    gain,
                    looping: mode == SoundPlayMode::Loop,
                    fade_out: None,
                });
            }
            SoundCommand::StopSlot { slot_id } => {
                for voice in &mut self.voices {
                    if voice.slot_id == slot_id && voice.fade_out.is_none() {
                        voice.fade_out = Some((0, self.fade_frames));
                        voice.looping = false;
                    }
                }
            }
            SoundCommand::StopAll => {
                for voice in &mut self.voices {
                    if voice.fade_out.is_none() {
                        voice.fade_out = Some((0, self.fade_frames));
                    }
                    voice.looping = false;
                }
            }
            SoundCommand::RemoveSlot { slot_id } => {
                for voice in &mut self.voices {
                    if voice.slot_id == slot_id && voice.fade_out.is_none() {
                        voice.fade_out = Some((0, self.fade_frames));
                        voice.looping = false;
                    }
                }
                if let Some(pos) = self.slots.iter().position(|s| s.slot_id == slot_id) {
                    let removed = self.slots.swap_remove(pos);
                    let _ = self.gc_tx.push(removed.samples);
                }
            }
        }
    }

    fn retire_voice(&mut self, idx: usize) {
        let removed = self.voices.swap_remove(idx);
        let _ = self.gc_tx.push(removed.samples);
    }
}

#[cfg(test)]
mod tests {
    use crate::decode::{PcmFrame, f32_to_i16};
    use super::*;

    fn test_clip(frames: usize, val: f32) -> SoundClip {
        let s = f32_to_i16(val);
        Arc::from(vec![[s, s]; frames].into_boxed_slice())
    }

    #[test]
    fn pcm_frame_is_compact_4_bytes() {
        assert_eq!(std::mem::size_of::<PcmFrame>(), 4);
    }

    #[test]
    fn stop_if_playing_toggles_active_sound_off_with_fade() {
        let (mut ctrl, mut player) = create_soundboard_pair(48_000);
        ctrl.upsert_slot(0, test_clip(4800, 0.5), 1.0, SoundPlayMode::StopIfPlaying);
        ctrl.trigger_slot(0);

        let mut buf = vec![[0.0, 0.0]; 240];
        assert!(player.render_block(&mut buf));
        assert!((buf[0][0] - 0.5).abs() < 1e-3);
        assert!(ctrl.is_slot_playing(0));

        // Tekan lagi -> berhenti setelah fade-out selesai.
        ctrl.trigger_slot(0);
        assert!(player.render_block(&mut buf));
        assert!(buf[239][0].abs() < 1e-4);
        assert!(!player.render_block(&mut buf));
        assert!(!ctrl.is_slot_playing(0));
    }

    #[test]
    fn overlap_mode_stacks_multiple_triggers() {
        let (mut ctrl, mut player) = create_soundboard_pair(48_000);
        ctrl.upsert_slot(1, test_clip(1000, 0.25), 1.0, SoundPlayMode::Overlap);
        ctrl.trigger_slot(1);
        ctrl.trigger_slot(1);

        let mut buf = vec![[0.0, 0.0]; 240];
        assert!(player.render_block(&mut buf));
        assert!((buf[0][0] - 0.5).abs() < 1e-3);
    }

    #[test]
    fn loop_mode_repeats_until_stopped() {
        let (mut ctrl, mut player) = create_soundboard_pair(48_000);
        ctrl.upsert_slot(2, test_clip(100, 0.3), 1.0, SoundPlayMode::Loop);
        ctrl.trigger_slot(2);

        let mut buf = vec![[0.0, 0.0]; 240];
        for _ in 0..5 {
            assert!(player.render_block(&mut buf));
            assert!((buf[239][0] - 0.3).abs() < 1e-3);
        }

        ctrl.stop_all();
        assert!(player.render_block(&mut buf));
        assert!(!player.render_block(&mut buf));
    }

    #[test]
    fn high_slot_ids_up_to_255_play_and_report_status() {
        let (mut ctrl, mut player) = create_soundboard_pair(48_000);
        for &sid in &[0u32, 64, 128, 255] {
            assert!(ctrl.upsert_slot(sid, test_clip(1000, 0.2), 1.0, SoundPlayMode::Overlap));
            assert!(ctrl.trigger_slot(sid));
        }

        let mut buf = vec![[0.0, 0.0]; 240];
        assert!(player.render_block(&mut buf));
        assert!(ctrl.is_slot_playing(0));
        assert!(ctrl.is_slot_playing(64));
        assert!(ctrl.is_slot_playing(128));
        assert!(ctrl.is_slot_playing(255));
        assert!(!ctrl.is_slot_playing(65));

        ctrl.remove_slot(255);
        assert!(player.render_block(&mut buf));
        assert!(!ctrl.is_slot_playing(255));
    }
}
