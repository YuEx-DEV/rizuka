use std::f32::consts::TAU;
use std::fs;
use std::path::Path;

use crate::SoundPlayMode;

/// Deskripsi suara contoh bawaan berlisensi CC0 untuk soundboard awal Rizuka.
#[derive(Copy, Clone, Debug)]
pub struct BuiltinSoundSpec {
    pub file_name: &'static str,
    pub pad_name: &'static str,
    pub default_hotkey: &'static str,
    pub default_mode: SoundPlayMode,
}

pub const BUILTIN_SOUNDS: [BuiltinSoundSpec; 6] = [
    BuiltinSoundSpec {
        file_name: "bruh.wav",
        pad_name: "Bruh",
        default_hotkey: "F1",
        default_mode: SoundPlayMode::StopIfPlaying,
    },
    BuiltinSoundSpec {
        file_name: "airhorn.wav",
        pad_name: "Airhorn",
        default_hotkey: "F2",
        default_mode: SoundPlayMode::Overlap,
    },
    BuiltinSoundSpec {
        file_name: "ketawa.wav",
        pad_name: "Ketawa",
        default_hotkey: "F3",
        default_mode: SoundPlayMode::StopIfPlaying,
    },
    BuiltinSoundSpec {
        file_name: "wow.wav",
        pad_name: "Wow",
        default_hotkey: "F4",
        default_mode: SoundPlayMode::StopIfPlaying,
    },
    BuiltinSoundSpec {
        file_name: "fail.wav",
        pad_name: "Fail",
        default_hotkey: "F5",
        default_mode: SoundPlayMode::StopIfPlaying,
    },
    BuiltinSoundSpec {
        file_name: "drum.wav",
        pad_name: "Drum",
        default_hotkey: "F6",
        default_mode: SoundPlayMode::Overlap,
    },
];

/// Memastikan berkas `.wav` contoh bawaan CC0 tersedia di `dir` (membuat jika belum ada).
pub fn ensure_builtin_wav_assets(dir: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    for spec in BUILTIN_SOUNDS {
        let path = dir.join(spec.file_name);
        if !path.exists() {
            let wav = synthesize_builtin_wav(spec.file_name);
            fs::write(&path, wav)?;
        }
    }
    Ok(())
}

/// Menghasilkan byte `.wav` (48 kHz stereo PCM 16-bit) untuk setiap suara sintetis bawaan CC0.
pub fn synthesize_builtin_wav(file_name: &str) -> Vec<u8> {
    let sr = 48_000u32;
    let samples = match file_name {
        "bruh.wav" => gen_bruh(sr),
        "airhorn.wav" => gen_airhorn(sr),
        "ketawa.wav" => gen_ketawa(sr),
        "wow.wav" => gen_wow(sr),
        "fail.wav" => gen_fail(sr),
        "drum.wav" => gen_drum(sr),
        _ => gen_wow(sr),
    };
    encode_wav_pcm16(&samples, sr)
}

fn gen_bruh(sr: u32) -> Vec<[f32; 2]> {
    let len = (sr as f32 * 0.55) as usize;
    let mut out = vec![[0.0, 0.0]; len];
    let mut phase = 0.0f32;
    let mut lp = 0.0f32;
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f32 / sr as f32;
        let frac = i as f32 / len as f32;
        let freq = 165.0 * (60.0 / 165.0_f32).powf(frac.powf(0.75));
        phase = (phase + freq / sr as f32) % 1.0;
        let saw = 2.0 * phase - 1.0;
        let sine = (phase * TAU).sin();
        let raw = saw * 0.45 + sine * 0.55;
        lp = lp * 0.85 + raw * 0.15;
        let env = attack_decay(t, 0.012, 0.54);
        let s = lp * env * 0.65;
        *slot = [s, s];
    }
    out
}

fn gen_airhorn(sr: u32) -> Vec<[f32; 2]> {
    let len = (sr as f32 * 0.92) as usize;
    let mut out = vec![[0.0, 0.0]; len];
    let bursts = [(0.0, 0.22), (0.28, 0.22), (0.56, 0.34)];
    for &(start, dur) in &bursts {
        let s_idx = (start * sr as f32) as usize;
        let b_len = (dur * sr as f32) as usize;
        let mut p1 = 0.0f32;
        let mut p2 = 0.0f32;
        for j in 0..b_len {
            if s_idx + j >= len {
                break;
            }
            let t = j as f32 / sr as f32;
            let pitch_drop = 1.0 - 0.015 * (t / dur);
            p1 = (p1 + 466.16 * pitch_drop / sr as f32) % 1.0;
            p2 = (p2 + 587.33 * pitch_drop / sr as f32) % 1.0;
            let saw1 = 2.0 * p1 - 1.0;
            let saw2 = 2.0 * p2 - 1.0;
            let sq = if p1 < 0.5 { 0.4 } else { -0.4 };
            let env = attack_decay(t, 0.015, dur);
            let val = (saw1 * 0.4 + saw2 * 0.35 + sq * 0.25) * env * 0.35;
            out[s_idx + j][0] += val;
            out[s_idx + j][1] += val;
        }
    }
    out
}

fn gen_ketawa(sr: u32) -> Vec<[f32; 2]> {
    let len = (sr as f32 * 0.72) as usize;
    let mut out = vec![[0.0, 0.0]; len];
    for step in 0..5 {
        let start = (step as f32 * 0.13 * sr as f32) as usize;
        let dur = 0.11f32;
        let b_len = (dur * sr as f32) as usize;
        let f0 = 460.0 - step as f32 * 35.0;
        let mut phase = 0.0f32;
        for j in 0..b_len {
            if start + j >= len {
                break;
            }
            let t = j as f32 / sr as f32;
            let f = f0 * (1.0 - 0.25 * (t / dur));
            phase = (phase + f / sr as f32) % 1.0;
            let tri = 1.0 - 4.0 * (phase - 0.5).abs();
            let env = attack_decay(t, 0.01, dur);
            let s = tri * env * 0.42;
            out[start + j][0] += s;
            out[start + j][1] += s;
        }
    }
    out
}

fn gen_wow(sr: u32) -> Vec<[f32; 2]> {
    let len = (sr as f32 * 0.72) as usize;
    let mut out = vec![[0.0, 0.0]; len];
    let mut phase = 0.0f32;
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f32 / sr as f32;
        let f = if t < 0.24 {
            280.0 + (720.0 - 280.0) * (t / 0.24)
        } else {
            720.0 * (320.0 / 720.0_f32).powf((t - 0.24) / 0.48)
        };
        phase = (phase + f / sr as f32) % 1.0;
        let s = (phase * TAU).sin() * attack_decay(t, 0.02, 0.72) * 0.45;
        *slot = [s, s];
    }
    out
}

fn gen_fail(sr: u32) -> Vec<[f32; 2]> {
    let notes = [
        (0.00, 0.24, 392.00_f32),
        (0.26, 0.24, 369.99),
        (0.52, 0.24, 349.23),
        (0.78, 0.52, 311.13),
    ];
    let len = (sr as f32 * 1.32) as usize;
    let mut out = vec![[0.0, 0.0]; len];
    for (idx, &(start, dur, freq)) in notes.iter().enumerate() {
        let s_idx = (start * sr as f32) as usize;
        let b_len = (dur * sr as f32) as usize;
        let mut phase = 0.0f32;
        for j in 0..b_len {
            if s_idx + j >= len {
                break;
            }
            let t = j as f32 / sr as f32;
            let bend = if idx == 3 {
                1.0 - 0.14 * (t / dur) + 0.015 * (t * 26.0).sin()
            } else {
                1.0 - 0.02 * (t / dur)
            };
            phase = (phase + freq * bend / sr as f32) % 1.0;
            let tri = 1.0 - 4.0 * (phase - 0.5).abs();
            let sine = (phase * TAU).sin();
            let env = attack_decay(t, 0.018, dur);
            let val = (tri * 0.6 + sine * 0.4) * env * 0.42;
            out[s_idx + j][0] += val;
            out[s_idx + j][1] += val;
        }
    }
    out
}

fn gen_drum(sr: u32) -> Vec<[f32; 2]> {
    let len = (sr as f32 * 0.88) as usize;
    let mut out = vec![[0.0, 0.0]; len];
    // "Ba-dum" toms
    for &(start, f0, f1) in &[(0.0f32, 195.0f32, 68.0f32), (0.19, 155.0, 56.0)] {
        let s_idx = (start * sr as f32) as usize;
        let b_len = (0.20 * sr as f32) as usize;
        let mut phase = 0.0f32;
        for j in 0..b_len {
            if s_idx + j >= len {
                break;
            }
            let t = j as f32 / sr as f32;
            let f = f0 * (f1 / f0).powf((t / 0.20).powf(0.45));
            phase = (phase + f / sr as f32) % 1.0;
            let env = (-t * 16.0).exp();
            let s = (phase * TAU).sin() * env * 0.65;
            out[s_idx + j][0] += s;
            out[s_idx + j][1] += s;
        }
    }
    // "Tss" cymbal sintetis (LCG noise + high-pass sederhana)
    let c_idx = (0.39 * sr as f32) as usize;
    let c_len = (0.48 * sr as f32) as usize;
    let mut rng = 0x1234_5678_u32;
    let mut prev_x = 0.0f32;
    let mut hp = 0.0f32;
    for j in 0..c_len {
        if c_idx + j >= len {
            break;
        }
        let t = j as f32 / sr as f32;
        rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
        let noise = ((rng >> 16) as i16 as f32) / 32768.0;
        hp = 0.82 * (hp + noise - prev_x);
        prev_x = noise;
        let env = (-t * 8.5).exp();
        let s = hp * env * 0.32;
        out[c_idx + j][0] += s;
        out[c_idx + j][1] += s;
    }
    out
}

#[inline]
fn attack_decay(t: f32, attack: f32, dur: f32) -> f32 {
    let a = if t < attack { t / attack } else { 1.0 };
    let tail = (dur - t).max(0.0);
    let release = 0.035;
    let r = if tail < release { tail / release } else { 1.0 };
    a * r
}

fn encode_wav_pcm16(samples: &[[f32; 2]], sample_rate: u32) -> Vec<u8> {
    let num_frames = samples.len() as u32;
    let data_bytes = num_frames * 4;
    let mut buf = Vec::with_capacity(44 + data_bytes as usize);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
    buf.extend_from_slice(&1u16.to_le_bytes()); // PCM format
    buf.extend_from_slice(&2u16.to_le_bytes()); // stereo
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(&(sample_rate * 4).to_le_bytes());
    buf.extend_from_slice(&4u16.to_le_bytes()); // block align
    buf.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_bytes.to_le_bytes());
    for &[l, r] in samples {
        let li = (l.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        let ri = (r.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        buf.extend_from_slice(&li.to_le_bytes());
        buf.extend_from_slice(&ri.to_le_bytes());
    }
    buf
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::decode_audio_bytes;

    #[test]
    fn synthesized_builtin_wavs_decode_cleanly_via_symphonia() {
        for spec in BUILTIN_SOUNDS {
            let bytes = synthesize_builtin_wav(spec.file_name);
            let decoded = decode_audio_bytes(&bytes, Some("wav"), 48_000).unwrap();
            assert!(!decoded.is_empty(), "{} kosong", spec.file_name);
        }
    }
}
