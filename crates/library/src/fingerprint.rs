//! Sound fingerprint for "find similar" and audio-based tags.
//!
//! A compact, L2-normalised vector built from timbre (log-mel band statistics),
//! spectral shape, envelope and tonality, so cosine similarity groups sounds that
//! *sound* alike. Pure Rust (rustfft); runs inside the one derive decode. The
//! storage/API also accept a neural embedding later (same `embedding` field).
use rustfft::{num_complex::Complex, FftPlanner};
use serde::{Deserialize, Serialize};

pub const MEL_BANDS: usize = 24;
/// Embedding layout: 24 mel means + 24 mel std + 12 chroma + 8 shape/envelope values.
pub const EMBEDDING_DIM: usize = MEL_BANDS * 2 + 12 + 8;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Fingerprint {
    pub bpm: Option<f64>,
    pub key: Option<String>,
    /// "loop" or "one-shot".
    pub kind: String,
    /// Audio character tags, e.g. "percussive", "tonal", "bright", "dark", "punchy", "sustained".
    pub character: Vec<String>,
    pub embedding: Vec<f32>,
}

fn mel(hz: f32) -> f32 {
    2595.0 * (1.0 + hz / 700.0).log10()
}

/// Build the fingerprint from interleaved float PCM.
pub fn fingerprint(interleaved: &[f32], channels: usize, rate: u32) -> Fingerprint {
    let channels = channels.max(1);
    let mono: Vec<f32> = interleaved
        .chunks(channels)
        .map(|frame| frame.iter().sum::<f32>() / channels as f32)
        .collect();
    let duration = mono.len() as f32 / rate.max(1) as f32;

    // Reuse the library's tempo/key/chroma analysis.
    // Only the first 30 s are analysed, so copy at most that much.
    let head = interleaved.len().min(rate as usize * 30 * channels);
    let audio = crate::audio::Audio { samples: interleaved[..head].to_vec(), sample_rate: rate, channels: channels as u16 };
    let analysis = crate::audio::analyze(&audio);
    let chroma: Vec<f32> = analysis.features.iter().skip(10).take(12).copied().collect();

    // Log-mel frames over at most the first 30 s.
    let n = 2048usize;
    let hop = 1024usize;
    let limit = mono.len().min(rate as usize * 30);
    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(n);
    let window: Vec<f32> = (0..n).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos()).collect();
    let (lo, hi) = (mel(30.0), mel((rate as f32 / 2.0).min(16_000.0)));
    let edges: Vec<f32> = (0..=MEL_BANDS + 1).map(|i| lo + (hi - lo) * i as f32 / (MEL_BANDS + 1) as f32).collect();
    let bin_mel: Vec<f32> = (0..n / 2).map(|i| mel(i as f32 * rate as f32 / n as f32)).collect();
    let mut frames: Vec<[f32; MEL_BANDS]> = Vec::new();
    let mut flux = Vec::new();
    let mut previous = vec![0f32; n / 2];
    let mut buffer = vec![Complex::new(0.0f32, 0.0); n];
    let mut start = 0;
    while start + n <= limit.max(n) && frames.len() < 1500 {
        for (i, b) in buffer.iter_mut().enumerate() {
            *b = Complex::new(mono.get(start + i).copied().unwrap_or(0.0) * window[i], 0.0);
        }
        fft.process(&mut buffer);
        let spectrum: Vec<f32> = buffer[..n / 2].iter().map(|c| c.norm()).collect();
        let mut bands = [0f32; MEL_BANDS];
        for (i, &amp) in spectrum.iter().enumerate() {
            let m = bin_mel[i];
            for b in 0..MEL_BANDS {
                let (l, c, r) = (edges[b], edges[b + 1], edges[b + 2]);
                let w = if m > l && m <= c { (m - l) / (c - l) } else if m > c && m < r { (r - m) / (r - c) } else { 0.0 };
                bands[b] += w * amp * amp;
            }
        }
        for v in &mut bands {
            *v = (*v + 1e-10).ln();
        }
        flux.push(spectrum.iter().zip(&previous).map(|(a, b)| (a - b).max(0.0)).sum::<f32>());
        previous = spectrum;
        frames.push(bands);
        start += hop;
        if mono.len() < n {
            break;
        }
    }
    let count = frames.len().max(1) as f32;
    let mut mean = [0f32; MEL_BANDS];
    let mut std = [0f32; MEL_BANDS];
    for f in &frames {
        for b in 0..MEL_BANDS {
            mean[b] += f[b] / count;
        }
    }
    for f in &frames {
        for b in 0..MEL_BANDS {
            std[b] += (f[b] - mean[b]).powi(2) / count;
        }
    }
    let overall = mean.iter().sum::<f32>() / MEL_BANDS as f32;
    let mean: Vec<f32> = mean.iter().map(|v| (v - overall) / 10.0).collect();
    let std: Vec<f32> = std.iter().map(|v| v.sqrt() / 10.0).collect();

    // Envelope: attack time and how much energy the first 10% carries.
    let peak_index = mono.iter().enumerate().fold((0, 0f32), |(pi, pv), (i, v)| if v.abs() > pv { (i, v.abs()) } else { (pi, pv) }).0;
    let attack = (peak_index as f32 / rate.max(1) as f32).min(1.0);
    let energy: f32 = mono.iter().map(|v| v * v).sum::<f32>().max(1e-12);
    let head = mono.len() / 10;
    let head_share = mono[..head].iter().map(|v| v * v).sum::<f32>() / energy;
    let mean_flux = flux.iter().sum::<f32>() / flux.len().max(1) as f32;
    let onset_rate = flux.iter().filter(|&&f| f > mean_flux * 2.0).count() as f32 / duration.max(0.1);
    let tonal = chroma.iter().cloned().fold(0f32, f32::max);
    let rms = analysis.features.first().copied().unwrap_or(0.0);
    let zcr = analysis.features.get(1).copied().unwrap_or(0.0);
    let centroid = analysis.features.get(2).copied().unwrap_or(0.0);

    let mut embedding = Vec::with_capacity(EMBEDDING_DIM);
    embedding.extend(&mean);
    embedding.extend(&std);
    embedding.extend(chroma.iter().map(|v| v * 2.0));
    embedding.extend([
        centroid * 2.0,
        zcr * 3.0,
        rms,
        attack,
        head_share,
        (onset_rate / 10.0).min(1.0),
        tonal * 2.0,
        (duration / 30.0).min(1.0),
    ]);
    embedding.resize(EMBEDDING_DIM, 0.0);
    let norm = embedding.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
    embedding.iter_mut().for_each(|v| *v /= norm);

    let is_loop = duration >= 2.5 && (analysis.bpm.is_some() || onset_rate >= 1.5);
    let mut character = Vec::new();
    if head_share > 0.5 && attack < 0.05 {
        character.push("punchy".to_owned());
    } else if head_share < 0.2 {
        character.push("sustained".to_owned());
    }
    if tonal > 0.18 && zcr < 0.15 {
        character.push("tonal".to_owned());
    } else if onset_rate > 2.0 || zcr > 0.2 {
        character.push("percussive".to_owned());
    }
    if centroid > 0.25 {
        character.push("bright".to_owned());
    } else if centroid < 0.08 {
        character.push("dark".to_owned());
    }
    Fingerprint {
        bpm: if is_loop { analysis.bpm } else { None },
        key: analysis.key,
        kind: if is_loop { "loop" } else { "one-shot" }.to_owned(),
        character,
        embedding,
    }
}

/// Cosine similarity of two L2-normalised embeddings.
pub fn similarity(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(freq: f32, secs: f32, rate: u32, decay: bool) -> Vec<f32> {
        (0..(secs * rate as f32) as usize)
            .flat_map(|i| {
                let t = i as f32 / rate as f32;
                let env = if decay { (-t * 18.0).exp() } else { 0.6 };
                let v = (t * freq * std::f32::consts::TAU).sin() * env;
                [v, v]
            })
            .collect()
    }

    fn noise_hits(secs: f32, rate: u32) -> Vec<f32> {
        let mut seed = 12345u32;
        (0..(secs * rate as f32) as usize)
            .flat_map(|i| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                let n = ((seed >> 16) as f32 / 32768.0) - 1.0;
                let t = (i % (rate as usize / 4)) as f32 / rate as f32;
                let v = n * (-t * 60.0).exp() * 0.8;
                [v, v]
            })
            .collect()
    }

    #[test]
    fn similar_sounds_score_higher_than_different_ones() {
        let rate = 44_100;
        let bass_a = fingerprint(&tone(55.0, 3.0, rate, false), 2, rate);
        let bass_b = fingerprint(&tone(58.0, 3.0, rate, false), 2, rate);
        let hats = fingerprint(&noise_hits(3.0, rate), 2, rate);
        assert_eq!(bass_a.embedding.len(), EMBEDDING_DIM);
        let same = similarity(&bass_a.embedding, &bass_b.embedding);
        let different = similarity(&bass_a.embedding, &hats.embedding);
        assert!(same > 0.9, "two sub-bass tones should match: {same}");
        assert!(same > different + 0.2, "bass vs hats should differ: {same} vs {different}");
    }

    #[test]
    fn character_and_kind_follow_the_audio() {
        let rate = 44_100;
        let pluck = fingerprint(&tone(440.0, 0.8, rate, true), 2, rate);
        assert_eq!(pluck.kind, "one-shot");
        assert!(pluck.character.contains(&"punchy".to_owned()), "{:?}", pluck.character);
        let hats = fingerprint(&noise_hits(4.0, rate), 2, rate);
        assert!(hats.character.contains(&"percussive".to_owned()), "{:?}", hats.character);
        assert!(hats.character.contains(&"bright".to_owned()), "{:?}", hats.character);
    }
}
