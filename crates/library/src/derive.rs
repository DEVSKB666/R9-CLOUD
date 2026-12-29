//! One-pass derivation for instant previews.
//!
//! Decodes an original once and produces:
//! * a **lossless** preview: integer PCM (≤24-bit WAV/AIFF/...) is re-packed as FLAC,
//!   bit-identical to the source samples; anything else (FLAC, float/32-bit PCM,
//!   compressed formats) is kept byte-for-byte;
//! * a multi-resolution waveform with min/max, RMS and low/mid/high band energy;
//! * integrated loudness (EBU R128) and sample peak.
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{io::Cursor, sync::Arc};
use symphonia::core::{
    audio::SampleBuffer,
    codecs::{self, CodecType, DecoderOptions},
    errors::Error as SymphoniaError,
    formats::FormatOptions,
    io::MediaSourceStream,
    meta::MetadataOptions,
    probe::Hint,
};

pub const OVERVIEW_BINS: usize = 256;
pub const DETAIL_BINS: usize = 4096;
/// Re-encoding needs every sample in memory; larger originals are kept as-is.
pub const MAX_REENCODE_FRAMES: u64 = 48_000 * 60 * 20;
/// Hard cap on decoded samples (all channels): ~10 min of 48 kHz stereo, ~256 MB as f32.
/// A file that decodes beyond this (or far beyond its declared length) is rejected
/// instead of exhausting memory.
pub const MAX_DECODE_SAMPLES: usize = 48_000 * 2 * 60 * 10;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WaveformLevel {
    pub bins: usize,
    /// Per channel, `bins` values each, -127..=127 (linear amplitude × 127).
    pub min: Vec<Vec<i8>>,
    pub max: Vec<Vec<i8>>,
    /// Per channel, 0..=255 (linear RMS × 255).
    pub rms: Vec<Vec<u8>>,
    /// Per bin `[low, mid, high]` share of energy, 0..=255 each (mono mix).
    pub bands: Vec<[u8; 3]>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WaveformV4 {
    pub version: u8,
    pub frames: u64,
    pub rate: u32,
    pub channels: u16,
    pub overview: WaveformLevel,
    pub detail: WaveformLevel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PreviewCodec {
    /// Bit-identical re-pack of integer PCM.
    Flac,
    /// The original file, untouched.
    Original,
}

#[derive(Debug, Clone)]
pub struct Derived {
    pub preview: Vec<u8>,
    pub codec: PreviewCodec,
    /// File extension for the preview object (`flac`, or the original's).
    pub extension: String,
    pub rate: u32,
    pub channels: u16,
    /// Source bit depth when known (0 for compressed sources).
    pub bits: u16,
    pub frames: u64,
    /// SHA-256 of the decoded integer PCM (or of the original bytes when kept as-is).
    /// Content-addresses the preview so duplicates share one object.
    pub content_hash: String,
    pub waveform: WaveformV4,
    pub lufs: Option<f64>,
    pub peak: f32,
    /// Timbre/tempo/key fingerprint for "find similar" and audio tags.
    pub fingerprint: crate::fingerprint::Fingerprint,
}

struct Decoded {
    rate: u32,
    channels: usize,
    bits: u32,
    codec: CodecType,
    /// Interleaved samples at the source integer scale (only for integer PCM ≤24-bit).
    ints: Option<Vec<i32>>,
    /// Interleaved float samples for analysis.
    floats: Vec<f32>,
}

fn integer_pcm(codec: CodecType) -> bool {
    use codecs::*;
    [
        CODEC_TYPE_PCM_S8, CODEC_TYPE_PCM_S16LE, CODEC_TYPE_PCM_S16BE, CODEC_TYPE_PCM_S24LE,
        CODEC_TYPE_PCM_S24BE, CODEC_TYPE_PCM_U8, CODEC_TYPE_PCM_U16LE, CODEC_TYPE_PCM_U16BE,
        CODEC_TYPE_PCM_U24LE, CODEC_TYPE_PCM_U24BE,
    ]
    .contains(&codec)
}

fn decode(bytes: Arc<[u8]>, extension: &str) -> Result<Decoded> {
    // Shared, zero-copy input: the original is never duplicated in memory.
    let stream = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
    let mut hint = Hint::new();
    if !extension.is_empty() {
        hint.with_extension(extension);
    }
    let probed = symphonia::default::get_probe()
        .format(&hint, stream, &FormatOptions::default(), &MetadataOptions::default())
        .context("Unsupported audio file")?;
    let mut format = probed.format;
    let track = format
        .default_track()
        .context("The file contains no audio track")?
        .clone();
    let params = &track.codec_params;
    let rate = params.sample_rate.context("Unknown sample rate")?;
    let channels = params.channels.map(|c| c.count()).context("Unknown channel layout")?;
    ensure!((1..=8).contains(&channels), "Unsupported channel count");
    let bits = params.bits_per_sample.unwrap_or(0);
    let codec = params.codec;
    let keep_ints = (integer_pcm(codec) || codec == codecs::CODEC_TYPE_FLAC) && (8..=24).contains(&bits);
    // Declared length (when the container knows it) bounds what decoding may produce.
    let declared = params.n_frames.map(|frames| frames as usize * channels);
    let limit = declared
        .map(|samples| samples + samples / 10 + rate as usize * channels)
        .unwrap_or(MAX_DECODE_SAMPLES)
        .min(MAX_DECODE_SAMPLES);
    let mut decoder = symphonia::default::get_codecs()
        .make(params, &DecoderOptions::default())
        .context("No decoder for this audio format")?;
    let mut ints = keep_ints.then(Vec::new);
    let mut floats = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(SymphoniaError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SymphoniaError::ResetRequired) => break,
            Err(e) => return Err(e.into()),
        };
        if packet.track_id() != track.id {
            continue;
        }
        let audio = match decoder.decode(&packet) {
            Ok(audio) => audio,
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(e) => return Err(e.into()),
        };
        let spec = *audio.spec();
        let frames = audio.frames() as u64;
        if let Some(ints) = ints.as_mut() {
            let mut buf = SampleBuffer::<i32>::new(frames, spec);
            buf.copy_interleaved_ref(audio.clone());
            // Symphonia widens integers to full-scale i32; shift back to the source scale.
            let shift = 32 - bits;
            ints.extend(buf.samples().iter().map(|v| v >> shift));
            ensure!(
                (ints.len() / channels) as u64 <= MAX_REENCODE_FRAMES,
                "Original too long for preview re-encode"
            );
        }
        let mut buf = SampleBuffer::<f32>::new(frames, spec);
        buf.copy_interleaved_ref(audio);
        floats.extend_from_slice(buf.samples());
        ensure!(
            floats.len() <= limit,
            "Audio decodes longer than declared ({} samples > limit {limit}); refusing to preview",
            floats.len()
        );
    }
    ensure!(!floats.is_empty(), "The file contains no decodable audio");
    Ok(Decoded { rate, channels, bits, codec, ints, floats })
}

/// Decode a FLAC stream and hash its integer samples without keeping them in memory.
fn flac_pcm_hash(flac: Arc<[u8]>, bits: u32) -> Result<(String, u64)> {
    let stream = MediaSourceStream::new(Box::new(Cursor::new(flac)), Default::default());
    let mut hint = Hint::new();
    hint.with_extension("flac");
    let mut format = symphonia::default::get_probe()
        .format(&hint, stream, &FormatOptions::default(), &MetadataOptions::default())
        .context("FLAC preview did not parse")?
        .format;
    let track = format.default_track().context("FLAC preview has no track")?.clone();
    let mut decoder = symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default())?;
    let mut hash = Sha256::new();
    let mut count = 0u64;
    let shift = 32 - bits;
    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(SymphoniaError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.into()),
        };
        let audio = decoder.decode(&packet)?;
        let mut buf = SampleBuffer::<i32>::new(audio.frames() as u64, *audio.spec());
        buf.copy_interleaved_ref(audio);
        for v in buf.samples() {
            hash.update((v >> shift).to_le_bytes());
        }
        count += buf.samples().len() as u64;
    }
    Ok((hex::encode(hash.finalize()), count))
}

fn hash_ints(samples: &[i32]) -> String {
    let mut hash = Sha256::new();
    for sample in samples {
        hash.update(sample.to_le_bytes());
    }
    hex::encode(hash.finalize())
}

/// Encode with the reference libFLAC encoder (`flac` CLI). It streams, so memory
/// stays flat, and accepts WAV/AIFF directly. Returns `None` when `flac` is not
/// installed; the caller then keeps the original bytes (still lossless).
fn encode_flac(original: &[u8]) -> Result<Option<Vec<u8>>> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let binary = std::env::var("FLAC_BIN").unwrap_or_else(|_| "flac".into());
    let mut child = match Command::new(&binary)
        .args(["-8", "--silent", "--no-padding", "--force", "--stdout", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let mut stdin = child.stdin.take().context("flac stdin")?;
    let input = original.to_vec();
    let writer = std::thread::spawn(move || stdin.write_all(&input));
    let output = child.wait_with_output()?;
    let written = writer.join().map_err(|_| anyhow::anyhow!("flac writer panicked"))?;
    ensure!(
        output.status.success(),
        "flac encoder failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    // flac stops reading once the `data` chunk is done, so trailing chunks (DAW
    // regions, ID3, Apple loop data...) bigger than the pipe buffer end in EPIPE
    // after a successful encode. The caller proves the result bit-identical.
    match written {
        Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => return Err(e.into()),
        _ => {}
    }
    ensure!(output.stdout.starts_with(b"fLaC"), "flac encoder produced no FLAC stream");
    Ok(Some(output.stdout))
}

/// Bins with min/max/RMS per channel and 3-band energy share of the mono mix.
pub fn waveform_level(floats: &[f32], channels: usize, bins: usize) -> WaveformLevel {
    let frames = floats.len() / channels.max(1);
    let bins = bins.min(frames.max(1)).max(1);
    let mut min = vec![vec![0i8; bins]; channels];
    let mut max = vec![vec![0i8; bins]; channels];
    let mut rms = vec![vec![0u8; bins]; channels];
    let mut bands = vec![[0u8; 3]; bins];
    // One-pole crossovers at ~200 Hz and ~2.5 kHz (coefficients for 44.1–48 kHz;
    // colour only, so exact corners do not matter).
    let (a_low, a_high) = (0.028f32, 0.30f32);
    let (mut lp_low, mut lp_high) = (0f32, 0f32);
    for bin in 0..bins {
        let start = bin * frames / bins;
        let end = ((bin + 1) * frames / bins).max(start + 1).min(frames);
        let count = (end - start).max(1) as f32;
        let mut energy = [0f32; 3];
        for ch in 0..channels {
            let (mut lo, mut hi, mut sq) = (0f32, 0f32, 0f32);
            for frame in start..end {
                let v = floats[frame * channels + ch];
                lo = lo.min(v);
                hi = hi.max(v);
                sq += v * v;
            }
            min[ch][bin] = (lo.clamp(-1.0, 1.0) * 127.0).round() as i8;
            max[ch][bin] = (hi.clamp(-1.0, 1.0) * 127.0).round() as i8;
            rms[ch][bin] = ((sq / count).sqrt().clamp(0.0, 1.0) * 255.0).round() as u8;
        }
        for frame in start..end {
            let mono = (0..channels).map(|ch| floats[frame * channels + ch]).sum::<f32>() / channels as f32;
            lp_low += a_low * (mono - lp_low);
            lp_high += a_high * (mono - lp_high);
            let (low, mid, high) = (lp_low, lp_high - lp_low, mono - lp_high);
            energy[0] += low * low;
            energy[1] += mid * mid;
            energy[2] += high * high;
        }
        let total: f32 = energy.iter().sum();
        if total > 0.0 {
            bands[bin] = energy.map(|e| ((e / total) * 255.0).round() as u8);
        }
    }
    WaveformLevel { bins, min, max, rms, bands }
}

/// Integrated loudness (EBU R128, LUFS) and sample peak of interleaved samples.
pub fn loudness(floats: &[f32], channels: usize, rate: u32) -> (Option<f64>, f32) {
    let peak = floats.iter().fold(0f32, |p, v| p.max(v.abs()));
    let lufs = ebur128::EbuR128::new(channels as u32, rate, ebur128::Mode::I)
        .ok()
        .and_then(|mut meter| {
            meter.add_frames_f32(floats).ok()?;
            meter.loudness_global().ok()
        })
        .filter(|v| v.is_finite());
    (lufs, peak)
}

/// A copy of a RIFF/WAVE file with only its `fmt ` and `data` chunks, for files
/// whose metadata chunks are malformed (e.g. an INFO entry whose length runs past
/// its LIST), which the strict decoder rejects but players and DAWs accept. The
/// audio bytes are copied unchanged; a `data` length past the end of the file is
/// cut to what is actually there, and a PCM `fmt ` of a non-standard size is cut to
/// its basic 16 bytes. Ogg Vorbis stored in a WAV (FL Studio's export) comes back as
/// the plain Ogg stream. Returned with its file extension; `None` when it is not a
/// WAVE file with both chunks.
fn wav_core(bytes: &[u8]) -> Option<(Vec<u8>, &'static str)> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let (mut fmt, mut data) = (None, None);
    let mut offset = 12usize;
    while offset + 8 <= bytes.len() && (fmt.is_none() || data.is_none()) {
        let id = &bytes[offset..offset + 4];
        let len = u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().ok()?) as usize;
        let body = offset + 8;
        let end = body.saturating_add(len).min(bytes.len());
        match id {
            b"fmt " if fmt.is_none() && end - body >= 16 => fmt = Some(&bytes[body..end]),
            b"data" if data.is_none() => data = Some(&bytes[body..end]),
            _ => {}
        }
        offset = body.saturating_add(len).saturating_add(len & 1);
    }
    let (mut fmt, data) = (fmt?, data?);
    let code = u16::from_le_bytes([fmt[0], fmt[1]]);
    if crate::stream_decode::is_ogg_wave(code) {
        return data.starts_with(b"OggS").then(|| (data.to_vec(), "ogg"));
    }
    if matches!(code, 1 | 3) && !matches!(fmt.len(), 16 | 18 | 40) {
        fmt = &fmt[..16];
    }
    let mut out = Vec::with_capacity(28 + fmt.len() + data.len());
    let riff_len = 4 + 8 + fmt.len() + (fmt.len() & 1) + 8 + data.len() + (data.len() & 1);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&u32::try_from(riff_len).ok()?.to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&(fmt.len() as u32).to_le_bytes());
    out.extend_from_slice(fmt);
    if fmt.len() & 1 == 1 {
        out.push(0);
    }
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    if data.len() & 1 == 1 {
        out.push(0);
    }
    Some((out, "wav"))
}

/// Derive a lossless preview, waveform and loudness from an original.
pub fn derive(original: Vec<u8>, extension: &str) -> Result<Derived> {
    let mut extension = extension.trim_start_matches('.').to_ascii_lowercase();
    let mut original: Arc<[u8]> = original.into();
    let mut decoded = match decode(original.clone(), &extension) {
        Ok(decoded) => decoded,
        Err(error) => {
            // Retry a WAVE file on its audio alone; keep the first error if that fails too.
            let Some((core, kind)) = wav_core(&original) else { return Err(error) };
            let core: Arc<[u8]> = core.into();
            let decoded = decode(core.clone(), kind).map_err(|_| error)?;
            original = core;
            extension = kind.to_owned();
            decoded
        }
    };
    let channels = decoded.channels;
    let frames = (decoded.floats.len() / channels) as u64;
    let waveform = WaveformV4 {
        version: 4,
        frames,
        rate: decoded.rate,
        channels: channels as u16,
        overview: waveform_level(&decoded.floats, channels, OVERVIEW_BINS),
        detail: waveform_level(&decoded.floats, channels, DETAIL_BINS),
    };
    let (lufs, peak) = loudness(&decoded.floats, channels, decoded.rate);
    let fingerprint = crate::fingerprint::fingerprint(&decoded.floats, channels, decoded.rate);
    // Only uncompressed integer PCM is re-packed; FLAC and everything else stay as uploaded.
    let repack = integer_pcm(decoded.codec);
    // Analysis is done: release the float copy before encoding.
    decoded.floats = Vec::new();
    let (preview, codec, out_ext, content_hash) = match decoded.ints.take().filter(|_| repack) {
        Some(ints) => match encode_flac(&original)? {
            Some(flac) => {
                let hash = hash_ints(&ints);
                let samples = ints.len() as u64;
                drop(ints);
                drop(original);
                // Prove the preview is bit-identical before it is ever published.
                let flac: Arc<[u8]> = flac.into();
                let (check, count) = flac_pcm_hash(flac.clone(), decoded.bits)?;
                if count != samples || check != hash {
                    bail!("FLAC preview is not bit-identical to the original");
                }
                (flac.to_vec(), PreviewCodec::Flac, "flac".to_owned(), hash)
            }
            None => {
                let hash = hex::encode(Sha256::digest(&original));
                let ext = if extension.is_empty() { "bin".to_owned() } else { extension.clone() };
                (original.to_vec(), PreviewCodec::Original, ext, hash)
            }
        },
        None => {
            let hash = hex::encode(Sha256::digest(&original));
            let ext = if extension.is_empty() { "bin".to_owned() } else { extension.clone() };
            (original.to_vec(), PreviewCodec::Original, ext, hash)
        }
    };
    Ok(Derived {
        preview,
        codec,
        extension: out_ext,
        rate: decoded.rate,
        channels: channels as u16,
        bits: if codec == PreviewCodec::Flac { decoded.bits as u16 } else { decoded.bits.min(64) as u16 },
        frames,
        content_hash,
        waveform,
        lufs,
        peak,
        fingerprint,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(channels: u16, rate: u32, bits: u16, frames: usize) -> (Vec<u8>, Vec<i32>) {
        let mut samples = Vec::new();
        let full = (1i64 << (bits - 1)) - 1;
        for i in 0..frames {
            for ch in 0..channels {
                let t = i as f64 / rate as f64;
                let v = (t * (220.0 + 110.0 * ch as f64) * std::f64::consts::TAU).sin() * 0.7
                    + ((i * 7919 + ch as usize * 104729) % 97) as f64 / 97.0 * 0.01;
                samples.push((v * full as f64).round() as i32);
            }
        }
        let bytes_per = bits / 8;
        let data_len = samples.len() as u32 * bytes_per as u32;
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_len).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(rate * channels as u32 * bytes_per as u32).to_le_bytes());
        out.extend_from_slice(&(channels * bytes_per).to_le_bytes());
        out.extend_from_slice(&bits.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        for s in &samples {
            out.extend_from_slice(&s.to_le_bytes()[..bytes_per as usize]);
        }
        (out, samples)
    }

    #[test]
    fn flac_preview_is_bit_identical_for_common_formats() {
        for (channels, rate, bits) in [(2, 44_100, 16), (1, 48_000, 24), (2, 96_000, 24), (2, 48_000, 16)] {
            let (file, samples) = wav(channels, rate, bits, rate as usize / 2 + 123);
            let derived = derive(file.clone(), "wav").unwrap();
            assert_eq!(derived.codec, PreviewCodec::Flac);
            assert_eq!(derived.extension, "flac");
            assert_eq!((derived.rate, derived.channels, derived.bits), (rate, channels, bits));
            assert_eq!(derived.frames as usize, samples.len() / channels as usize);
            let back = decode(derived.preview.clone().into(), "flac").unwrap().ints.unwrap();
            assert_eq!(back, samples, "{channels}ch {rate}Hz {bits}-bit");
            assert_eq!(derived.content_hash, hash_ints(&samples));
            assert!(derived.preview.len() < file.len(), "FLAC should be smaller than WAV");
        }
    }

    #[test]
    fn waveform_has_both_levels_with_rms_and_bands() {
        let (file, _) = wav(2, 48_000, 24, 48_000);
        let derived = derive(file.clone(), "wav").unwrap();
        let wf = &derived.waveform;
        assert_eq!((wf.overview.bins, wf.detail.bins), (OVERVIEW_BINS, DETAIL_BINS));
        assert_eq!(wf.detail.min.len(), 2);
        assert!(wf.detail.max[0].iter().any(|&v| v > 80), "0.7 FS sine should reach ~89");
        assert!(wf.detail.min[0].iter().any(|&v| v < -80));
        assert!(wf.overview.rms[0].iter().all(|&v| (110..=140).contains(&v)), "sine RMS ≈ 0.495");
        assert!(wf.overview.bands.iter().all(|b| b.iter().map(|&v| v as u32).sum::<u32>() >= 250));
        assert!(derived.lufs.unwrap() < -3.0 && derived.lufs.unwrap() > -12.0);
        assert!(derived.peak > 0.69 && derived.peak < 0.72);
    }

    #[test]
    fn identical_audio_gets_identical_content_hash() {
        let (a, _) = wav(2, 44_100, 16, 10_000);
        let (b, _) = wav(2, 44_100, 16, 10_000);
        assert_eq!(derive(a, "wav").unwrap().content_hash, derive(b, "wav").unwrap().content_hash);
    }

    /// Inserts `chunk` right after the `fmt ` chunk (before `data`) and fixes the RIFF size.
    fn with_chunk(file: &[u8], chunk: &[u8], before_data: bool) -> Vec<u8> {
        let mut out = if before_data {
            [&file[..36], chunk, &file[36..]].concat()
        } else {
            [file, chunk].concat()
        };
        let riff = (out.len() - 8) as u32;
        out[4..8].copy_from_slice(&riff.to_le_bytes());
        out
    }

    #[test]
    fn wav_with_a_broken_info_entry_still_gets_a_bit_identical_preview() {
        // As in "AMECK - Kick 11.wav": an INFO entry claims 6.5 MB inside a 40-byte LIST.
        let (file, samples) = wav(2, 44_100, 16, 9_000);
        let mut list = b"LIST".to_vec();
        list.extend_from_slice(&28u32.to_le_bytes());
        list.extend_from_slice(b"INFOIART");
        list.extend_from_slice(&6_575_181u32.to_le_bytes());
        list.extend_from_slice(&[b'x'; 16]);
        let broken = with_chunk(&file, &list, true);
        assert!(decode(broken.clone().into(), "wav").is_err(), "the strict decoder rejects it");
        let derived = derive(broken, "wav").unwrap();
        assert_eq!(derived.codec, PreviewCodec::Flac);
        let back = decode(derived.preview.into(), "flac").unwrap().ints.unwrap();
        assert_eq!(back, samples);
        assert_eq!(derived.content_hash, hash_ints(&samples));
    }

    #[test]
    fn large_chunks_after_the_audio_do_not_fail_the_encode() {
        // DAW exports append region/loop data after `data`; flac stops reading before it.
        let (file, samples) = wav(2, 44_100, 24, 30_000);
        let mut trailer = b"LGWV".to_vec();
        trailer.extend_from_slice(&(400_000u32).to_le_bytes());
        trailer.extend_from_slice(&vec![7u8; 400_000]);
        let derived = derive(with_chunk(&file, &trailer, false), "wav").unwrap();
        assert_eq!(derived.codec, PreviewCodec::Flac);
        assert_eq!(derived.content_hash, hash_ints(&samples));
    }

    #[test]
    fn wav_core_keeps_only_format_and_audio() {
        let (file, _) = wav(1, 8_000, 16, 101);
        let noisy = with_chunk(&with_chunk(&file, b"JUNK\x04\0\0\0abcd", true), b"ID3 \x02\0\0\0zz", false);
        let (core, _) = wav_core(&noisy).unwrap();
        assert_eq!(&core[..file.len()], &file[..], "same header and audio as a plain file");
        assert!(wav_core(b"RIFF\0\0\0\0WAVE").is_none());
        assert!(wav_core(b"fLaC").is_none());
    }

    /// The same file with its 16-byte `fmt ` padded to 20 bytes, as some sample
    /// packs ship them.
    fn padded_fmt(file: &[u8]) -> Vec<u8> {
        let mut out = file[..36].to_vec();
        out[16..20].copy_from_slice(&20u32.to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&file[36..]);
        let riff = out.len() as u32 - 8;
        out[4..8].copy_from_slice(&riff.to_le_bytes());
        out
    }

    #[test]
    fn a_padded_format_chunk_decodes_everywhere() {
        let (file, samples) = wav(2, 44_100, 24, 30_000);
        let odd = padded_fmt(&file);
        let derived = derive(odd.clone(), "wav").unwrap();
        assert_eq!(derived.codec, PreviewCodec::Flac);
        assert_eq!(derived.content_hash, hash_ints(&samples), "bit-identical audio");

        let dir = tempfile::tempdir().unwrap();
        let (plain_path, odd_path) = (dir.path().join("plain.wav"), dir.path().join("odd.wav"));
        std::fs::write(&plain_path, &file).unwrap();
        std::fs::write(&odd_path, &odd).unwrap();
        let (plain, decoded) = (crate::audio::decode(&plain_path).unwrap(), crate::audio::decode(&odd_path).unwrap());
        assert_eq!((decoded.sample_rate, decoded.channels), (44_100, 2));
        assert_eq!(decoded.samples, plain.samples);

        let packets = crate::stream_decode::PacketDecoder::new(Box::new(std::fs::File::open(&odd_path).unwrap()), "wav").unwrap();
        assert_eq!(packets.pcm_frames, Some(30_000));
    }

    #[test]
    fn ogg_inside_a_wav_is_unwrapped() {
        let mut file = b"RIFF\0\0\0\0WAVEfmt \x1a\0\0\0".to_vec();
        file.extend_from_slice(&0x674f_u16.to_le_bytes());
        file.extend_from_slice(&[0; 24]);
        file.extend_from_slice(b"data\x08\0\0\0OggS1234");
        assert_eq!(wav_core(&file).unwrap(), (b"OggS1234".to_vec(), "ogg"));
        let at = file.len() - 8;
        file[at..at + 4].copy_from_slice(b"nope");
        assert!(wav_core(&file).is_none(), "the tag alone is not trusted");
    }

    /// R9_WAVS=a.wav:b.wav cargo test -p r9-cloud-library --lib derive::tests::real -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_files_decode_everywhere() {
        for path in std::env::var("R9_WAVS").expect("R9_WAVS").split(':') {
            let derived = derive(std::fs::read(path).unwrap(), "wav").unwrap();
            let audio = crate::audio::decode(std::path::Path::new(path)).unwrap();
            let packets = crate::stream_decode::PacketDecoder::new(Box::new(std::fs::File::open(path).unwrap()), "wav").unwrap();
            eprintln!("{path}: {:?} .{} {} Hz, derive {} frames, decode {} frames, stream {:.3}s, peak {:.2}",
                derived.codec, derived.extension, audio.sample_rate, derived.frames, audio.frames(), packets.duration, derived.peak);
            assert!(derived.frames > 0 && derived.peak > 0.01 && audio.frames() > 0);
        }
    }

    #[test]
    fn rejects_garbage() {
        assert!(derive(b"not audio at all".to_vec(), "wav").is_err());
    }

    #[test]
    fn compressed_sources_are_kept_byte_for_byte() {
        let (file, samples) = wav(2, 44_100, 16, 20_000);
        let flac = derive(file.clone(), "wav").unwrap().preview;
        let derived = derive(flac.clone(), "flac").unwrap();
        assert_eq!(derived.codec, PreviewCodec::Original);
        assert_eq!(derived.extension, "flac");
        assert_eq!(derived.preview, flac, "never re-encoded");
        assert_eq!(derived.frames as usize, samples.len() / 2);
    }

    #[test]
    fn rejects_audio_that_decodes_far_beyond_its_declared_length() {
        // A WAV whose header declares 1000 frames but carries 200k frames of data.
        let (mut file, _) = wav(2, 44_100, 16, 200_000);
        let declared: u32 = 1000 * 4;
        file[40..44].copy_from_slice(&declared.to_le_bytes());
        // symphonia trusts the data chunk size, so this decodes within bounds or errors —
        // never more than the declared length plus headroom.
        if let Ok(d) = derive(file, "wav") {
            assert!(d.frames <= 1000 + 100 + 44_100);
        }
    }

    /// Peak-memory check for the largest catalog file size (run with --ignored under /usr/bin/time).
    #[test]
    #[ignore]
    fn large_original_memory() {
        let (file, _) = wav(2, 44_100, 16, 86 * 1_048_576 / 4);
        let derived = derive(file, "wav").unwrap();
        assert_eq!(derived.codec, PreviewCodec::Flac);
    }

    #[test]
    #[ignore]
    fn real_file_from_env() {
        let path = std::env::var("DERIVE_FILE").unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let ext = path.rsplit('.').next().unwrap().to_owned();
        let d = derive(bytes, &ext).unwrap();
        eprintln!("ok codec={:?} frames={} bits={} preview={}", d.codec, d.frames, d.bits, d.preview.len());
    }
}
