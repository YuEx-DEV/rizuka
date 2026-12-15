use std::fs::File;
use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;

use audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Async, FixedAsync, PolynomialDegree, Resampler};
use symphonia::core::codecs::CodecParameters;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;

use crate::error::SoundboardError;

/// Satu frame audio stereo `f32` (`[L, R]`) untuk buffer kerja real-time di thread mixer.
pub type StereoSample = [f32; 2];

/// Satu frame audio stereo `i16` kompak (`[L, R]`, 4 byte/frame — hemat 50% RAM dibanding `f32`)
/// untuk penyimpanan klip soundboard di memori dengan rentang dinamis 96 dB (setara CD/WAV 16-bit).
pub type PcmFrame = [i16; 2];

/// Klip audio yang sudah didekode, di-resample ke 48 kHz, dan dikunci ke slice tepat-ukuran
/// (`Arc<[PcmFrame]>` tanpa kapasitas `Vec` berlebih).
pub type SoundClip = Arc<[PcmFrame]>;

const STREAM_CHUNK_FRAMES: usize = 2048;

/// Mengonversi sampel `f32` (`-1.0..=1.0`) secara aman menjadi `i16` (anti-NaN/Inf).
#[inline]
pub fn f32_to_i16(v: f32) -> i16 {
    if v.is_finite() {
        (v.clamp(-1.0, 1.0) * 32767.0).round() as i16
    } else {
        0
    }
}

/// Mendekode berkas audio (`.wav`, `.mp3`, `.ogg`, `.flac`) menjadi [`SoundClip`] stereo `i16`
/// yang sudah di-resample secara *streaming* ke `target_sample_rate` (biasanya `48_000` Hz).
pub fn decode_audio_file(
    path: &Path,
    target_sample_rate: u32,
) -> Result<SoundClip, SoundboardError> {
    let file = File::open(path)?;
    let ext = path.extension().and_then(|e| e.to_str());
    decode_media_source(Box::new(file), ext, target_sample_rate)
}

/// Mendekode byte audio di memori menjadi [`SoundClip`] stereo `i16` pada `target_sample_rate`.
pub fn decode_audio_bytes(
    bytes: &[u8],
    extension_hint: Option<&str>,
    target_sample_rate: u32,
) -> Result<SoundClip, SoundboardError> {
    let cursor = Cursor::new(bytes.to_vec());
    decode_media_source(Box::new(cursor), extension_hint, target_sample_rate)
}

struct StreamingResampler {
    resampler: Async<f32>,
    pending_interleaved: Vec<f32>,
    out_interleaved: Vec<f32>,
    chunk_frames: usize,
}

impl StreamingResampler {
    fn new(source_rate: u32, target_rate: u32) -> Result<Self, SoundboardError> {
        let ratio = target_rate as f64 / source_rate.max(8_000) as f64;
        let resampler = Async::<f32>::new_poly(
            ratio,
            1.1,
            PolynomialDegree::Cubic,
            STREAM_CHUNK_FRAMES,
            2,
            FixedAsync::Input,
        )
        .map_err(|e| SoundboardError::Resample(e.to_string()))?;
        let out_max = resampler.output_frames_max().max(STREAM_CHUNK_FRAMES * 2) + 64;
        Ok(Self {
            resampler,
            pending_interleaved: Vec::with_capacity(STREAM_CHUNK_FRAMES * 4),
            out_interleaved: vec![0.0f32; out_max * 2],
            chunk_frames: STREAM_CHUNK_FRAMES,
        })
    }

    fn push_and_drain(
        &mut self,
        interleaved: &[f32],
        channels: usize,
        dst: &mut Vec<PcmFrame>,
    ) -> Result<(), SoundboardError> {
        append_interleaved_to_f32_stereo(interleaved, channels, &mut self.pending_interleaved);

        let chunk_floats = self.chunk_frames * 2;
        let mut consumed_floats = 0usize;
        while self.pending_interleaved.len() - consumed_floats >= chunk_floats {
            let slice = &self.pending_interleaved[consumed_floats..consumed_floats + chunk_floats];
            let in_adapter = InterleavedSlice::new(slice, 2, self.chunk_frames)
                .map_err(|e| SoundboardError::Resample(e.to_string()))?;
            let out_frames_cap = self.out_interleaved.len() / 2;
            let mut out_adapter =
                InterleavedSlice::new_mut(&mut self.out_interleaved, 2, out_frames_cap)
                    .map_err(|e| SoundboardError::Resample(e.to_string()))?;
            let (_used, produced) = self
                .resampler
                .process_into_buffer(&in_adapter, &mut out_adapter, None)
                .map_err(|e| SoundboardError::Resample(e.to_string()))?;
            for i in 0..produced {
                dst.push([
                    f32_to_i16(self.out_interleaved[i * 2]),
                    f32_to_i16(self.out_interleaved[i * 2 + 1]),
                ]);
            }
            consumed_floats += chunk_floats;
        }
        if consumed_floats > 0 {
            self.pending_interleaved.drain(..consumed_floats);
        }
        Ok(())
    }

    fn finish(mut self, dst: &mut Vec<PcmFrame>) -> Result<(), SoundboardError> {
        let rem_frames = self.pending_interleaved.len() / 2;
        if rem_frames == 0 {
            return Ok(());
        }
        let needed_out = self.resampler.process_all_needed_output_len(rem_frames);
        if self.out_interleaved.len() < needed_out * 2 {
            self.out_interleaved.resize(needed_out * 2, 0.0);
        }
        let in_adapter = InterleavedSlice::new(&self.pending_interleaved[..rem_frames * 2], 2, rem_frames)
            .map_err(|e| SoundboardError::Resample(e.to_string()))?;
        let mut out_adapter =
            InterleavedSlice::new_mut(&mut self.out_interleaved[..needed_out * 2], 2, needed_out)
                .map_err(|e| SoundboardError::Resample(e.to_string()))?;
        let (_used, produced) = self
            .resampler
            .process_all_into_buffer(&in_adapter, &mut out_adapter, rem_frames, None)
            .map_err(|e| SoundboardError::Resample(e.to_string()))?;
        for i in 0..produced {
            dst.push([
                f32_to_i16(self.out_interleaved[i * 2]),
                f32_to_i16(self.out_interleaved[i * 2 + 1]),
            ]);
        }
        Ok(())
    }
}

fn decode_media_source(
    source: Box<dyn MediaSource>,
    extension_hint: Option<&str>,
    target_sample_rate: u32,
) -> Result<SoundClip, SoundboardError> {
    let mss = MediaSourceStream::new(source, Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = extension_hint {
        hint.with_extension(ext);
    }

    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|e| SoundboardError::Decode(e.to_string()))?;

    let track = format
        .default_track(TrackType::Audio)
        .ok_or(SoundboardError::NoAudioTrack)?;
    let track_id = track.id;
    let Some(CodecParameters::Audio(audio_params)) = &track.codec_params else {
        return Err(SoundboardError::NoAudioTrack);
    };

    // Estimasi awal jumlah frame agar tidak terlalu sering realokasi saat membaca file besar.
    let est_frames = track
        .num_frames
        .and_then(|n| {
            let sr = audio_params.sample_rate.unwrap_or(target_sample_rate).max(1);
            let scaled = (n as u128 * target_sample_rate as u128) / sr as u128;
            usize::try_from(scaled).ok()
        })
        .unwrap_or(0)
        .min(target_sample_rate as usize * 600); // batasi pre-reserve maksimal 10 menit

    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(audio_params, &AudioDecoderOptions::default())
        .map_err(|e| SoundboardError::Decode(e.to_string()))?;

    let mut out_pcm: Vec<PcmFrame> = Vec::with_capacity(est_frames);
    let mut temp_interleaved: Vec<f32> = Vec::new();
    let mut active_resampler: Option<(u32, StreamingResampler)> = None;

    loop {
        let packet = match format.next_packet() {
            Ok(Some(pkt)) => pkt,
            Ok(None) => break,
            Err(SymphoniaError::IoError(ref err))
                if err.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(err) => return Err(SoundboardError::Decode(err.to_string())),
        };

        if packet.track_id != track_id {
            continue;
        }

        match decoder.decode(&packet) {
            Ok(decoded) => {
                if decoded.is_empty() {
                    continue;
                }
                let spec = decoded.spec();
                let source_rate = spec.rate();
                let ch_count = spec.channels().count().max(1);

                temp_interleaved.clear();
                decoded.copy_to_vec_interleaved::<f32>(&mut temp_interleaved);

                if source_rate == target_sample_rate {
                    if let Some((_, old)) = active_resampler.take() {
                        old.finish(&mut out_pcm)?;
                    }
                    append_interleaved_to_i16_stereo(&temp_interleaved, ch_count, &mut out_pcm);
                } else {
                    let need_new = active_resampler
                        .as_ref()
                        .is_none_or(|(sr, _)| *sr != source_rate);
                    if need_new {
                        if let Some((_, old)) = active_resampler.take() {
                            old.finish(&mut out_pcm)?;
                        }
                        let rs = StreamingResampler::new(source_rate, target_sample_rate)?;
                        active_resampler = Some((source_rate, rs));
                    }
                    if let Some((_, ref mut rs)) = active_resampler {
                        rs.push_and_drain(&temp_interleaved, ch_count, &mut out_pcm)?;
                    }
                }
            }
            Err(SymphoniaError::DecodeError(_) | SymphoniaError::IoError(_)) => continue,
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
            }
            Err(err) => return Err(SoundboardError::Decode(err.to_string())),
        }
    }

    if let Some((_, rs)) = active_resampler.take() {
        rs.finish(&mut out_pcm)?;
    }

    if out_pcm.is_empty() {
        return Err(SoundboardError::EmptyAudio);
    }

    apply_edge_micro_fades(&mut out_pcm, target_sample_rate);
    Ok(Arc::from(out_pcm.into_boxed_slice()))
}

fn append_interleaved_to_i16_stereo(src: &[f32], channels: usize, dst: &mut Vec<PcmFrame>) {
    if channels == 1 {
        dst.reserve(src.len());
        for &s in src {
            let v = f32_to_i16(s);
            dst.push([v, v]);
        }
    } else {
        dst.reserve(src.len() / channels);
        for frame in src.chunks_exact(channels) {
            dst.push([f32_to_i16(frame[0]), f32_to_i16(frame[1])]);
        }
    }
}

fn append_interleaved_to_f32_stereo(src: &[f32], channels: usize, dst: &mut Vec<f32>) {
    if channels == 1 {
        dst.reserve(src.len() * 2);
        for &s in src {
            let v = if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 };
            dst.push(v);
            dst.push(v);
        }
    } else {
        dst.reserve((src.len() / channels) * 2);
        for frame in src.chunks_exact(channels) {
            let l = if frame[0].is_finite() { frame[0].clamp(-1.0, 1.0) } else { 0.0 };
            let r = if frame[1].is_finite() { frame[1].clamp(-1.0, 1.0) } else { 0.0 };
            dst.push(l);
            dst.push(r);
        }
    }
}

/// Memberi fade-in & fade-out singkat ~2 ms di ujung klip agar tidak bunyi "klik"
/// saat klip mulai diputar atau berulang dalam mode Loop.
fn apply_edge_micro_fades(samples: &mut [PcmFrame], sample_rate: u32) {
    let fade_frames = ((sample_rate as usize * 2) / 1000).min(samples.len() / 2);
    if fade_frames == 0 {
        return;
    }
    for (i, sample) in samples.iter_mut().take(fade_frames).enumerate() {
        let g = (i + 1) as f32 / fade_frames as f32;
        sample[0] = (sample[0] as f32 * g).round() as i16;
        sample[1] = (sample[1] as f32 * g).round() as i16;
    }
    let len = samples.len();
    for i in 0..fade_frames {
        let g = (fade_frames - i - 1) as f32 / fade_frames as f32;
        let slot = &mut samples[len - fade_frames + i];
        slot[0] = (slot[0] as f32 * g).round() as i16;
        slot[1] = (slot[1] as f32 * g).round() as i16;
    }
}
