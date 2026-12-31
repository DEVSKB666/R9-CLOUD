use anyhow::{bail, ensure, Context, Result};
use rustfft::{num_complex::Complex, FftPlanner};
use std::{fs::File, path::Path};
use symphonia::core::{
    audio::SampleBuffer, codecs::DecoderOptions, errors::Error, formats::FormatOptions,
    io::MediaSourceStream, meta::MetadataOptions, probe::Hint,
};

pub use symphonia::core::io::{MediaSource, ReadOnlySource};

pub const MAX_SAMPLES: usize = 24_000_000;
#[derive(Clone, Debug)]
pub struct Audio {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    pub channels: u16,
}
impl Audio {
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels as usize
    }
    pub fn duration(&self) -> f64 {
        self.frames() as f64 / self.sample_rate as f64
    }
    /// Up to `seconds` of audio centred in the track: a song's tempo and key
    /// read better from its middle than from an intro.
    pub fn middle(&self, seconds: f64) -> Audio {
        let channels = self.channels.max(1) as usize;
        let want = ((seconds * self.sample_rate as f64) as usize).min(self.frames());
        let start = (self.frames() - want) / 2;
        Audio {
            samples: self.samples[start * channels..(start + want) * channels].to_vec(),
            sample_rate: self.sample_rate,
            channels: self.channels,
        }
    }
    pub fn mono(&self) -> Vec<f32> {
        self.samples
            .chunks_exact(self.channels as usize)
            .map(|x| x.iter().sum::<f32>() / self.channels as f32)
            .collect()
    }
}

pub fn decode(path: &Path) -> Result<Audio> {
    let file = File::open(path).context("Cannot open audio file")?;
    decode_source(
        Box::new(file),
        path.extension().and_then(|v| v.to_str()),
        None,
        MAX_SAMPLES,
    )
    .map(|v| v.0)
}

/// Full-length decoding for whole songs (stem separation). Allows up to
/// `LONG_MAX_SAMPLES` interleaved samples (~25 min of 44.1 kHz stereo).
pub const LONG_MAX_SAMPLES: usize = 132_300_000;
pub fn decode_long(path: &Path) -> Result<Audio> {
    let file = File::open(path).context("Cannot open audio file")?;
    decode_source(
        Box::new(file),
        path.extension().and_then(|v| v.to_str()),
        None,
        LONG_MAX_SAMPLES,
    )
    .map(|v| v.0)
}

/// Bounded preview decoding. The caller may supply a range-backed remote source.
/// Returns the clip and the full duration only when the container reports it.
pub fn decode_preview(
    source: Box<dyn MediaSource>,
    extension: &str,
) -> Result<(Audio, Option<f64>)> {
    decode_source(source, Some(extension), Some(12.0), MAX_SAMPLES).map(|v| (v.0, v.1))
}

pub fn decode_preview_with_cover(
    source: Box<dyn MediaSource>,
    extension: &str,
) -> Result<(Audio, Option<f64>, Option<Vec<u8>>)> {
    decode_source(source, Some(extension), Some(12.0), MAX_SAMPLES)
}

fn decode_source(
    input: Box<dyn MediaSource>,
    extension: Option<&str>,
    seconds: Option<f64>,
    cap: usize,
) -> Result<(Audio, Option<f64>, Option<Vec<u8>>)> {
    let input = if extension.is_some_and(|ext| ext.eq_ignore_ascii_case("wav")) {
        crate::stream_decode::compatible_wave(input, true)?
    } else {
        input
    };
    let source = MediaSourceStream::new(input, Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = extension {
        hint.with_extension(ext);
    }
    let mut probed = symphonia::default::get_probe()
        .format(
            &hint,
            source,
            &FormatOptions::default(),
            &MetadataOptions {
                limit_metadata_bytes: symphonia::core::meta::Limit::Maximum(1024 * 1024),
                limit_visual_bytes: symphonia::core::meta::Limit::Maximum(10 * 1024 * 1024),
            },
        )
        .context("Unsupported or damaged audio file")?;
    let choose = |revision: &symphonia::core::meta::MetadataRevision| {
        revision
            .visuals()
            .iter()
            .filter(|v| {
                v.data.len() <= 10 * 1024 * 1024
                    && matches!(
                        v.media_type.as_str(),
                        "image/jpeg" | "image/png" | "image/webp"
                    )
            })
            .min_by_key(|v| {
                if v.usage == Some(symphonia::core::meta::StandardVisualKey::FrontCover) {
                    0
                } else {
                    1
                }
            })
            .map(|v| v.data.to_vec())
    };
    let outer = probed
        .metadata
        .get()
        .and_then(|m| m.current().and_then(choose));
    let mut format = probed.format;
    let cover = outer.or_else(|| format.metadata().current().and_then(choose));
    let track = format
        .default_track()
        .context("Audio has no default track")?;
    let total_duration = track
        .codec_params
        .n_frames
        .zip(track.codec_params.sample_rate)
        .map(|(n, rate)| n as f64 / rate as f64);
    let id = track.id;
    let mut decoder =
        symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default())?;
    let mut audio = Audio {
        samples: vec![],
        sample_rate: 0,
        channels: 0,
    };
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.into()),
        };
        if packet.track_id() != id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(v) => v,
            Err(Error::DecodeError(_)) => continue,
            Err(e) => return Err(e.into()),
        };
        let spec = *decoded.spec();
        ensure!(
            (1..=8).contains(&spec.channels.count()),
            "Audio must have 1–8 channels"
        );
        ensure!(
            (8000..=384000).contains(&spec.rate),
            "Unsupported sample rate"
        );
        if audio.sample_rate != 0 {
            ensure!(
                audio.sample_rate == spec.rate && audio.channels as usize == spec.channels.count(),
                "Changing audio format is unsupported"
            );
        }
        audio.sample_rate = spec.rate;
        audio.channels = spec.channels.count() as u16;
        ensure!(
            decoded.capacity().saturating_mul(spec.channels.count()) <= cap,
            "Decoded packet exceeds the memory limit"
        );
        let mut buf = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        buf.copy_interleaved_ref(decoded);
        let limit = seconds.map(|s| (s * spec.rate as f64) as usize * spec.channels.count());
        let remaining = limit
            .map(|n| n.saturating_sub(audio.samples.len()))
            .unwrap_or(usize::MAX);
        let count = buf.samples().len().min(remaining);
        ensure!(
            audio.samples.len() + count <= cap,
            if cap > MAX_SAMPLES {
                "This song is too long (about 25 minutes at most)"
            } else {
                "This file exceeds the 96 MB decoded-audio limit; split long stems before importing"
            }
        );
        audio.samples.extend(buf.samples()[..count].iter().map(|v| {
            if v.is_finite() {
                *v
            } else {
                0.0
            }
        }));
        if limit.is_some_and(|n| audio.samples.len() >= n) {
            break;
        }
    }
    ensure!(
        !audio.samples.is_empty() && audio.sample_rate != 0,
        "Audio file is empty"
    );
    Ok((audio, total_duration, cover))
}

pub fn write_wav(path: &Path, audio: &Audio) -> Result<()> {
    let mut writer = hound::WavWriter::create(
        path,
        hound::WavSpec {
            channels: audio.channels,
            sample_rate: audio.sample_rate,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        },
    )?;
    for &sample in &audio.samples {
        writer.write_sample(if sample.is_finite() { sample } else { 0.0 })?;
    }
    writer.finalize()?;
    // Windows needs write access for FlushFileBuffers; a read-only handle fails
    // with "Access is denied".
    std::fs::OpenOptions::new().write(true).open(path)?.sync_all()?;
    Ok(())
}

pub fn waveform(audio: &Audio, bins: usize) -> Vec<f32> {
    let mono = audio.mono();
    let step = mono.len().div_ceil(bins).max(1);
    let mut out: Vec<f32> = mono
        .chunks(step)
        .map(|c| c.iter().fold(0.0_f32, |a, v| a.max(v.abs())))
        .collect();
    let max = out.iter().copied().fold(0.0_f32, f32::max).max(0.01);
    for v in &mut out {
        *v = (*v / max).sqrt().clamp(0.0, 1.0);
    }
    out.resize(bins, 0.0);
    out.truncate(bins);
    out
}

pub fn render(audio: &Audio, source_bpm: Option<f64>, spec: &crate::RenderSpec) -> Result<Audio> {
    spec.validate()?;
    let ratio = match (source_bpm, spec.tempo) {
        (Some(src), Some(target)) if src > 0.0 => target / src,
        _ => 1.0,
    };
    ensure!(
        (0.125..=8.0).contains(&ratio),
        "Tempo change exceeds the supported range"
    );
    let frames = (audio.frames() as f64 / ratio).round().max(1.0) as usize;
    ensure!(
        frames.saturating_mul(audio.channels as usize) <= MAX_SAMPLES,
        "Rendered audio would exceed the memory limit"
    );
    let mut out = if (ratio - 1.0).abs() < 0.00001 && spec.semitones.abs() < 0.00001 {
        audio.clone()
    } else {
        let mut stretcher =
            signalsmith_stretch::Stretch::preset_default(audio.channels as u32, audio.sample_rate);
        stretcher.set_transpose_factor_semitones(spec.semitones, None);
        let mut samples = vec![0.0; frames * audio.channels as usize];
        ensure!(
            stretcher.exact(&audio.samples, &mut samples),
            "The audio renderer could not process this clip"
        );
        Audio {
            samples,
            sample_rate: audio.sample_rate,
            channels: audio.channels,
        }
    };
    if spec.reverse {
        let channels = out.channels as usize;
        let len = out.frames();
        for a in 0..len / 2 {
            for c in 0..channels {
                out.samples
                    .swap(a * channels + c, (len - 1 - a) * channels + c);
            }
        }
    }
    for v in &mut out.samples {
        *v = (*v * spec.gain).clamp(-1.0, 1.0);
    }
    Ok(out)
}

pub fn resample_stereo(audio: &Audio, rate: u32) -> Audio {
    let count = (audio.frames() as f64 * rate as f64 / audio.sample_rate as f64).round() as usize;
    let mut out = vec![0.0; count * 2];
    let ch = audio.channels as usize;
    for i in 0..count {
        let pos = i as f64 * audio.sample_rate as f64 / rate as f64;
        let a = (pos.floor() as usize).min(audio.frames() - 1);
        let b = (a + 1).min(audio.frames() - 1);
        let t = pos.fract() as f32;
        for c in 0..2 {
            let c = c.min(ch - 1);
            out[i * 2 + c.min(1)] =
                audio.samples[a * ch + c] * (1.0 - t) + audio.samples[b * ch + c] * t;
        }
        if ch == 1 {
            out[i * 2 + 1] = out[i * 2];
        }
    }
    Audio {
        samples: out,
        sample_rate: rate,
        channels: 2,
    }
}

/// Band-limited (FFT) resampling of interleaved audio, length-preserving in
/// time: the result has `round(frames * to / from)` frames.
pub fn resample_hq(samples: &[f32], channels: usize, from: u32, to: u32) -> Result<Vec<f32>> {
    use rubato::{FftFixedIn, Resampler};
    ensure!(channels > 0, "No channels to resample");
    let frames = samples.len() / channels;
    if from == to || frames == 0 {
        return Ok(samples.to_vec());
    }
    let target = (frames as f64 * to as f64 / from as f64).round() as usize;
    let mut resampler = FftFixedIn::<f32>::new(from as usize, to as usize, 1024, 2, channels)
        .context("Cannot create resampler")?;
    let delay = resampler.output_delay();
    let mut planar: Vec<Vec<f32>> = (0..channels)
        .map(|c| samples.iter().skip(c).step_by(channels).copied().collect())
        .collect();
    let mut out: Vec<Vec<f32>> = vec![Vec::with_capacity(target + delay + 2048); channels];
    let mut pos = 0;
    while out[0].len() < target + delay {
        let need = resampler.input_frames_next();
        let chunk: Vec<&[f32]>;
        let block = if pos + need <= frames {
            chunk = planar.iter().map(|c| &c[pos..pos + need]).collect();
            resampler.process(&chunk, None)?
        } else if pos < frames {
            chunk = planar.iter().map(|c| &c[pos..]).collect();
            resampler.process_partial(Some(&chunk), None)?
        } else {
            resampler.process_partial::<&[f32]>(None, None)?
        };
        pos += need;
        for (o, b) in out.iter_mut().zip(block) {
            o.extend(b);
        }
    }
    planar.clear();
    let mut result = vec![0.0; target * channels];
    for (c, o) in out.iter().enumerate() {
        for i in 0..target {
            result[i * channels + c] = o.get(delay + i).copied().unwrap_or(0.0);
        }
    }
    Ok(result)
}

pub struct Analysis {
    pub bpm: Option<f64>,
    pub key: Option<String>,
    pub features: Vec<f32>,
}
pub fn analyze(audio: &Audio) -> Analysis {
    let mono = audio.mono();
    let max_len = mono.len().min(audio.sample_rate as usize * 30);
    let mono = &mono[..max_len];
    let rms = (mono.iter().map(|v| v * v).sum::<f32>() / mono.len() as f32).sqrt();
    let zcr = mono
        .windows(2)
        .filter(|w| w[0].signum() != w[1].signum())
        .count() as f32
        / mono.len() as f32;
    let n = 4096;
    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(n);
    let mut buffer = vec![Complex::new(0.0, 0.0); n];
    let mut chroma = [0.0_f32; 12];
    let mut bands = [0.0_f32; 6];
    let mut centroid = 0.0;
    let mut total = 0.0;
    for start in (0..mono.len()).step_by(n * 2).take(160) {
        for (i, b) in buffer.iter_mut().enumerate() {
            let v = mono.get(start + i).copied().unwrap_or(0.0);
            *b = Complex::new(
                v * (0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos()),
                0.0,
            );
        }
        fft.process(&mut buffer);
        for (i, v) in buffer.iter().enumerate().take(n / 2).skip(1) {
            let hz = i as f32 * audio.sample_rate as f32 / n as f32;
            let amp = v.norm();
            total += amp;
            centroid += hz * amp;
            let band = if hz < 100.0 {
                0
            } else if hz < 300.0 {
                1
            } else if hz < 1000.0 {
                2
            } else if hz < 3000.0 {
                3
            } else if hz < 8000.0 {
                4
            } else {
                5
            };
            bands[band] += amp;
            // Only resolved spectral peaks vote; broad noise and leakage used to dominate chroma.
            if (55.0..=5000.0).contains(&hz)
                && i + 1 < n / 2
                && amp > buffer[i - 1].norm()
                && amp > buffer[i + 1].norm()
            {
                let left = buffer[i - 1].norm().max(1e-9).ln();
                let mid = amp.max(1e-9).ln();
                let right = buffer[i + 1].norm().max(1e-9).ln();
                let offset = (0.5 * (left - right) / (left - 2.0 * mid + right)).clamp(-0.5, 0.5);
                let peak_hz = (i as f32 + offset) * audio.sample_rate as f32 / n as f32;
                let midi = (69.0 + 12.0 * (peak_hz / 440.0).log2()).round() as i32;
                chroma[midi.rem_euclid(12) as usize] += amp.sqrt();
            }
        }
    }
    for v in &mut bands {
        *v /= total.max(1e-9);
    }
    let chroma_total = chroma.iter().sum::<f32>().max(1e-9);
    for v in &mut chroma {
        *v /= chroma_total;
    }
    let key = if rms > 0.002 && zcr < 0.28 {
        key_from_chroma(&chroma)
    } else {
        None
    };
    let bpm = estimate_bpm(mono, audio.sample_rate);
    let mut features = vec![
        rms.min(1.0),
        zcr,
        (centroid / total.max(1e-9) / 16000.0).min(1.0),
        (audio.duration() as f32 / 30.0).min(1.0),
    ];
    features.extend(bands);
    features.extend(chroma);
    Analysis { bpm, key, features }
}

/// The musical key a pitch-class profile best fits (Krumhansl-Schmuckler), as
/// "A minor" / "C# major", or `None` when the profile is too flat or too close
/// between two keys to call. `chroma[0]` is C; any non-negative weights work.
pub fn key_from_chroma(chroma: &[f32; 12]) -> Option<String> {
    key_scores(chroma).filter(|k| k.clear).map(|k| k.key)
}

/// A key call with how sure it is: the best key, the runner-up, and the
/// correlation gap between them.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyCall {
    pub key: String,
    pub second: String,
    /// Correlation of the best key with the profile, -1..1.
    pub score: f32,
    /// Best minus second; small means two keys fit nearly as well.
    pub margin: f32,
    /// Clear enough to name on its own (the rule `key_from_chroma` uses).
    pub clear: bool,
}

fn key_scores(chroma: &[f32; 12]) -> Option<KeyCall> {
    let total = chroma.iter().sum::<f32>();
    if !(total > 0.0) {
        return None;
    }
    let chroma: Vec<f32> = chroma.iter().map(|v| v / total).collect();
    let major = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
    let minor = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];
    let mut keys = vec![];
    for tonic in 0..12 {
        for (mode, profile) in [("major", major), ("minor", minor)] {
            let xmean = chroma.iter().sum::<f32>() / 12.;
            let ymean = profile.iter().sum::<f32>() / 12.;
            let dot: f32 = (0..12).map(|i| (chroma[(i + tonic) % 12] - xmean) * (profile[i] - ymean)).sum();
            let norm = (chroma.iter().map(|x| (x - xmean).powi(2)).sum::<f32>()
                * profile.iter().map(|y| (y - ymean).powi(2)).sum::<f32>())
            .sqrt();
            keys.push((dot / norm.max(1e-9), tonic, mode));
        }
    }
    keys.sort_by(|a, b| b.0.total_cmp(&a.0));
    let names = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    let pitched_bins = chroma.iter().filter(|&&v| v > 0.07).count();
    let margin = keys[0].0 - keys[1].0;
    Some(KeyCall {
        key: format!("{} {}", names[keys[0].1], keys[0].2),
        second: format!("{} {}", names[keys[1].1], keys[1].2),
        score: keys[0].0,
        margin,
        clear: pitched_bins >= 3 && keys[0].0 > 0.65 && margin > 0.08,
    })
}

/// Pitch-class energy of a stretch of mono audio, from resolved spectral
/// peaks only (as `analyze` does), normalised to sum 1.
fn chroma_of(mono: &[f32], rate: u32) -> Option<[f32; 12]> {
    let n = 4096;
    if mono.len() < n * 4 {
        return None;
    }
    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(n);
    let mut buffer = vec![Complex::new(0.0, 0.0); n];
    let mut chroma = [0.0_f32; 12];
    for start in (0..mono.len().saturating_sub(n)).step_by(n) {
        for (i, b) in buffer.iter_mut().enumerate() {
            let v = mono[start + i];
            *b = Complex::new(v * (0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos()), 0.0);
        }
        fft.process(&mut buffer);
        for i in 1..n / 2 - 1 {
            let hz = i as f32 * rate as f32 / n as f32;
            let amp = buffer[i].norm();
            if (55.0..=5000.0).contains(&hz) && amp > buffer[i - 1].norm() && amp > buffer[i + 1].norm() {
                let left = buffer[i - 1].norm().max(1e-9).ln();
                let mid = amp.max(1e-9).ln();
                let right = buffer[i + 1].norm().max(1e-9).ln();
                let offset = (0.5 * (left - right) / (left - 2.0 * mid + right)).clamp(-0.5, 0.5);
                let peak_hz = (i as f32 + offset) * rate as f32 / n as f32;
                let midi = (69.0 + 12.0 * (peak_hz / 440.0).log2()).round() as i32;
                chroma[midi.rem_euclid(12) as usize] += amp.sqrt();
            }
        }
    }
    let total = chroma.iter().sum::<f32>();
    (total > 0.0).then(|| chroma.map(|v| v / total))
}

/// A whole song's key, read from several stretches across it rather than one,
/// so a bridge or a quiet intro cannot decide it alone.
#[derive(Debug, Clone, PartialEq)]
pub struct SongKey {
    /// The key the whole song's profile fits best.
    pub key: Option<String>,
    /// The next best key, often its relative major/minor.
    pub second: Option<String>,
    /// 0..1: how many stretches agree, weighted by how clearly each called it.
    pub confidence: f32,
    /// Stretches measured, and how many named the winning key.
    pub windows: usize,
    pub agreeing: usize,
}

/// Measure `windows` evenly spaced stretches of `seconds` each, sum their
/// profiles for the song's key, and count how many stretches agree with it.
pub fn song_key(audio: &Audio, windows: usize, seconds: f64) -> SongKey {
    let mono = audio.mono();
    let rate = audio.sample_rate;
    let len = (seconds * rate as f64) as usize;
    let windows = windows.max(1);
    let mut total = [0.0_f32; 12];
    let mut calls: Vec<(String, f32)> = Vec::new();
    let usable = mono.len().saturating_sub(len);
    for w in 0..windows {
        let start = if windows == 1 { usable / 2 } else { usable * w / (windows - 1) };
        let slice = &mono[start.min(mono.len())..(start + len).min(mono.len())];
        // A silent or noisy stretch has no key to give.
        let rms = (slice.iter().map(|v| v * v).sum::<f32>() / slice.len().max(1) as f32).sqrt();
        if rms < 0.002 {
            continue;
        }
        let Some(chroma) = chroma_of(slice, rate) else { continue };
        for (t, c) in total.iter_mut().zip(chroma) {
            *t += c;
        }
        if let Some(call) = key_scores(&chroma) {
            calls.push((call.key, call.margin.max(0.0)));
        }
    }
    let whole = key_scores(&total);
    let Some(whole) = whole.filter(|w| w.score > 0.5) else {
        return SongKey { key: None, second: None, confidence: 0.0, windows: calls.len(), agreeing: 0 };
    };
    let agreeing = calls.iter().filter(|(k, _)| *k == whole.key).count();
    let weight: f32 = calls.iter().map(|(_, m)| m + 0.02).sum();
    let agree_weight: f32 = calls.iter().filter(|(k, _)| *k == whole.key).map(|(_, m)| m + 0.02).sum();
    let confidence = if weight > 0.0 { (agree_weight / weight) * (whole.margin / 0.12).min(1.0) } else { 0.0 };
    SongKey { key: Some(whole.key), second: Some(whole.second), confidence: (confidence * 100.0).round() / 100.0, windows: calls.len(), agreeing }
}

fn estimate_bpm(mono: &[f32], rate: u32) -> Option<f64> {
    if mono.len() < rate as usize * 2 {
        return None;
    }
    let hop = (rate as usize / 400).max(1);
    let energy: Vec<f32> = mono
        .chunks(hop)
        .map(|c| (c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32).sqrt())
        .collect();
    let onset: Vec<f32> = energy.windows(2).map(|c| (c[1] - c[0]).max(0.0)).collect();
    let power: f32 = onset.iter().map(|x| x * x).sum();
    if power < 1e-7 {
        return None;
    }
    let hz = rate as f64 / hop as f64;
    // Resolve the octave ambiguity of autocorrelation using stable onset intervals.
    // Only use this shortcut when several consecutive intervals agree.
    let peak = onset.iter().copied().fold(0.0_f32, f32::max);
    let mut positions = Vec::new();
    for i in 1..onset.len().saturating_sub(1) {
        if onset[i] > peak * 0.18
            && onset[i] >= onset[i - 1]
            && onset[i] > onset[i + 1]
            && positions
                .last()
                .is_none_or(|&last| i - last > (hz * 0.12) as usize)
        {
            positions.push(i);
        }
    }
    let mut intervals: Vec<f64> = positions
        .windows(2)
        .map(|v| (v[1] - v[0]) as f64 / hz)
        .collect();
    if intervals.len() >= 4 {
        intervals.sort_by(f64::total_cmp);
        let median = intervals[intervals.len() / 2];
        let consistent = intervals
            .iter()
            .filter(|&&v| (v - median).abs() < median * 0.04)
            .count();
        if consistent * 10 >= intervals.len() * 9 && (60.0 / 210.0..=60.0 / 55.0).contains(&median)
        {
            let average = intervals
                .iter()
                .filter(|&&v| (v - median).abs() < median * 0.04)
                .sum::<f64>()
                / consistent as f64;
            return Some((60.0 / average * 10.).round() / 10.);
        }
    }
    let mut best = (0.0_f32, 0_usize);
    let correlation = |lag: usize| -> f32 {
        if lag >= onset.len() {
            return 0.;
        }
        onset[..onset.len() - lag]
            .iter()
            .zip(&onset[lag..])
            .map(|(a, b)| a * b)
            .sum::<f32>()
            / power
    };
    for lag in (hz * 60.0 / 200.0) as usize..=(hz * 60.0 / 55.0) as usize {
        let score = correlation(lag);
        if score > best.0 {
            best = (score, lag);
        }
    }
    if best.0 < 0.22 || best.1 == 0 {
        None
    } else {
        let left = correlation(best.1 - 1);
        let right = correlation(best.1 + 1);
        let denominator = left - 2.0 * best.0 + right;
        let offset = if denominator.abs() > 1e-9 {
            (0.5 * (left - right) / denominator).clamp(-0.5, 0.5)
        } else {
            0.
        };
        Some((hz * 60.0 / (best.1 as f64 + offset as f64) * 10.0).round() / 10.0)
    }
}

pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let norm = (a.iter().map(|x| x * x).sum::<f32>() * b.iter().map(|x| x * x).sum::<f32>()).sqrt();
    dot / norm.max(1e-9)
}

pub fn validate_audio_extension(path: &Path) -> Result<&str> {
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
    if ["wav", "wave", "aif", "aiff", "flac", "mp3"]
        .iter()
        .any(|v| ext.eq_ignore_ascii_case(v))
    {
        Ok(ext)
    } else {
        bail!("Supported formats: WAV, AIFF, FLAC and MP3")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_middle_of_a_track_is_taken_whole_frames() {
        let audio = Audio { samples: (0..200).map(|v| v as f32).collect(), sample_rate: 10, channels: 2 };
        let mid = audio.middle(4.0);
        assert_eq!((mid.frames(), mid.samples[0], mid.samples[1]), (40, 60.0, 61.0));
        assert_eq!(audio.middle(60.0).frames(), 100, "a short track is used whole");
    }

    /// Chords of a key as sine tones, `seconds` each, at 22.05 kHz mono.
    fn progression(chords: &[&[f32]], seconds: f32) -> Audio {
        let rate = 22_050;
        let per = (seconds * rate as f32) as usize;
        let mut samples = Vec::with_capacity(per * chords.len());
        for chord in chords {
            for i in 0..per {
                let t = i as f32 / rate as f32;
                samples.push(chord.iter().map(|hz| (std::f32::consts::TAU * hz * t).sin()).sum::<f32>() * 0.15);
            }
        }
        Audio { samples, sample_rate: rate, channels: 1 }
    }

    #[test]
    fn a_song_key_comes_from_every_stretch_and_says_how_sure_it_is() {
        // A minor: Am, F, C, G, Am (A C E / F A C / C E G / G B D), two seconds each, twice.
        let (a, c, d, e, f, g, b): (f32, f32, f32, f32, f32, f32, f32) = (220.0, 261.63, 293.66, 329.63, 349.23, 392.0, 246.94);
        let bars: [[f32; 3]; 5] = [[a, c, e], [f, a, c], [c, e, g], [g, b, d], [a, c, e]];
        let chords: Vec<&[f32]> = bars.iter().chain(bars.iter()).map(|ch| ch.as_slice()).collect();
        let song = progression(&chords, 2.0);
        let k = song_key(&song, 5, 4.0);
        let key = k.key.as_deref().unwrap_or_default();
        assert!(key == "A minor" || key == "C major", "the relative pair: {k:?}");
        assert!(k.windows >= 4 && k.agreeing >= 2, "{k:?}");
        assert!((0.0..=1.0).contains(&k.confidence));
        // Silence has no key at all.
        let quiet = Audio { samples: vec![0.0; 22_050 * 10], sample_rate: 22_050, channels: 1 };
        assert_eq!(song_key(&quiet, 5, 4.0).key, None);
    }
}
