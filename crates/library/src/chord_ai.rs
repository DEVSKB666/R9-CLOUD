//! Chords and beats of a song, from two TorchScript models run by the stems
//! runtime (see tools/chords-ai): lv-chordia's chord ensemble (ISMIR 2019)
//! and beat_this (ISMIR 2024). This file is the host side, a port of
//! tools/chords-ai/parity.py: chunking, stitching, beat peak picking and the
//! chord HMM (lv-chordia's XHMMDecoder without beat constraints).

use crate::stems::StemModel;
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};

pub const SAMPLE_RATE: u32 = 22_050;
const HOP: usize = 512;
const BEAT_HOP: usize = 441;
const BEAT_FPS: f64 = 50.0;
/// Context dropped at each side of a chord chunk (the network sees whole
/// chunks; frames near an edge lack context).
const CHORD_MARGIN: usize = 20 * SAMPLE_RATE as usize;
const BEAT_BORDER: usize = 6;
/// lv-chordia XHMMDecoder.diff_trans_penalty (log domain).
const CHANGE_PENALTY: f64 = 30.0;

/// Written by tools/chords-ai/export.py next to the models.
#[derive(Clone, Debug, Deserialize)]
pub struct ModelInfo {
    pub chord_samples: usize,
    pub chord_frames: usize,
    pub heads: [usize; 6],
    pub beat_samples: usize,
    pub beat_frames: usize,
    pub sample_rate: u32,
}

/// One chord the decoder can choose: indices into the six network heads.
#[derive(Clone, Debug)]
pub struct VocabEntry {
    pub name: String,
    triad: usize,
    bass: i32,
    ext: [i32; 4],
}

/// chord_list.json: `[[name, triad, bass + 1, 7th, 9th, 11th, 13th], ...]`.
pub fn parse_vocab(json: &str) -> Result<Vec<VocabEntry>> {
    let rows: Vec<(String, i64, i64, i64, i64, i64, i64)> =
        serde_json::from_str(json).context("Bad chord list")?;
    ensure!(!rows.is_empty() && rows[0].0 == "N", "The chord list must start with N");
    Ok(rows
        .into_iter()
        .map(|(name, triad, bass, a, b, c, d)| VocabEntry {
            name,
            triad: triad.max(0) as usize,
            bass: bass as i32,
            ext: [a as i32, b as i32, c as i32, d as i32],
        })
        .collect())
}

/// Another chord a span could be (the model's free choice, or a choice in
/// the key).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Guess {
    pub label: String,
    pub root: Option<u8>,
    pub quality: Option<String>,
    pub bass: Option<u8>,
}

impl Guess {
    fn of(label: &str) -> Self {
        let (root, quality, bass) = parse_label(label);
        Self { label: label.to_string(), root, quality, bass }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ChordSpan {
    pub start: f64,
    pub end: f64,
    /// As the model names it (Harte syntax), e.g. `A:min7`, `C:maj/5`, `N`.
    pub label: String,
    /// Pitch class of the root, None for no chord.
    pub root: Option<u8>,
    /// The app's chord quality (`maj`, `min`, `7`, `m7`, ...).
    pub quality: Option<String>,
    /// Pitch class of the bass note when it is not the root.
    pub bass: Option<u8>,
    /// Share of the span where the model, free of the key, hears this same
    /// chord (0..1). Missing on charts from before the key lock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f32>,
    /// What the model hears most in the span when free of the key, when that
    /// is another chord.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heard: Option<Guess>,
    /// The next likeliest chords in the key, likeliest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<Guess>,
}

/// The song's constant tempo grid: beat `k` sounds at `offset + k * 60 / bpm`
/// seconds, and a bar starts on every beat where `k % per_bar == 0`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Grid {
    pub bpm: f64,
    /// A downbeat, in `[0, one bar)` seconds.
    pub offset: f64,
    pub per_bar: u32,
    /// Most beats sit on the grid. When false the song's tempo moves (a live
    /// band, a tempo change) and the chart follows the detected beats.
    #[serde(default = "yes")]
    pub steady: bool,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Key {
    pub tonic: u8,
    pub minor: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Transcript {
    pub duration: f64,
    pub bpm: f64,
    pub beats: Vec<f64>,
    pub downbeats: Vec<f64>,
    pub chords: Vec<ChordSpan>,
    #[serde(default)]
    pub grid: Option<Grid>,
    #[serde(default)]
    pub key: Option<Key>,
    /// The notes the song plays (Basic Pitch on its separated parts).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub played: Option<Played>,
}

/// The notes a song plays, in seconds: its instruments (without vocals and
/// drums) and its bass line.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Played {
    pub keys: Vec<crate::notes_ai::Note>,
    pub bass: Vec<crate::notes_ai::Note>,
}

impl Transcript {
    /// Charts saved before the grid and key existed get them from their
    /// beats and chords.
    pub fn fill_in(&mut self) {
        if self.grid.is_none() {
            self.grid = Some(fit_grid(&self.beats, &self.downbeats));
        }
        if let Some(grid) = self.grid {
            self.bpm = grid.bpm;
        }
        if self.key.is_none() {
            self.key = song_key(&self.chords);
        }
    }
}

/// A transcript and the chord model's probabilities it was decoded from
/// (frames x heads), kept so the chords can be decoded again in another key.
pub struct Analysis {
    pub transcript: Transcript,
    pub probs: Vec<f32>,
}

/// `progress(stage, done, total)`; stages are "chords" and "beats".
pub fn transcribe(
    mono: &[f32],
    chords: &mut dyn StemModel,
    beats: &mut dyn StemModel,
    info: &ModelInfo,
    vocab: &[VocabEntry],
    progress: &mut dyn FnMut(&'static str, usize, usize),
    cancel: &AtomicBool,
) -> Result<Analysis> {
    ensure!(info.sample_rate == SAMPLE_RATE, "The chord models expect 22.05 kHz audio");
    ensure!(mono.len() >= SAMPLE_RATE as usize, "The song is shorter than a second");
    let probs = chord_probs(mono, chords, info, progress, cancel)?;
    let logits = beat_logits(mono, beats, info, progress, cancel)?;
    let beat_times = peaks(&logits.iter().map(|f| f[0]).collect::<Vec<_>>());
    let downbeats = snap(&peaks(&logits.iter().map(|f| f[1]).collect::<Vec<_>>()), &beat_times);
    let grid = fit_grid(&beat_times, &downbeats);
    let (chords, key) = decode_song(&probs, &info.heads, vocab, None, &chord_beats(&grid, &beat_times, mono.len() as f64 / SAMPLE_RATE as f64), grid.per_bar as usize);
    let transcript = Transcript {
        duration: mono.len() as f64 / SAMPLE_RATE as f64,
        bpm: grid.bpm,
        beats: beat_times,
        downbeats,
        chords,
        grid: Some(grid),
        key,
        played: None,
    };
    Ok(Analysis { transcript, probs })
}

/// The chords in a key (the song's own when `key` is None): the model's free
/// decode finds the key, a decode that may only choose chords in that key
/// gives the chart, and each chord is scored against the free decode.
///
/// With `beats` (seconds), chords change only on a beat: the frames between
/// two beats vote together, as songs change chord on the beat.
pub fn decode_song(probs: &[f32], heads: &[usize; 6], vocab: &[VocabEntry], key: Option<Key>, beats: &[f64], per_bar: usize) -> (Vec<ChordSpan>, Option<Key>) {
    let width: usize = heads.iter().sum();
    let frames = probs.len() / width;
    if frames == 0 || vocab.is_empty() {
        return (Vec::new(), key);
    }
    let obs = observations(probs, width, heads, vocab);
    let m = vocab.len();
    let bounds = segments(beats, frames);
    let mut seg_obs = sum_segments(&obs, m, &bounds);
    if !beats.is_empty() && per_bar > 0 {
        seg_obs = with_repeats(&seg_obs, m, &beat_features(probs, width, heads, &bounds), per_bar);
    }
    let decode = |allowed: Option<&[bool]>| expand(&viterbi(&seg_obs, m, allowed), &bounds, frames);
    let free = decode(None);
    let free_spans = spans(&free, vocab);
    let Some(key) = key.or_else(|| song_key(&free_spans)) else {
        return (free_spans, None);
    };
    let allowed: Vec<bool> = vocab.iter().enumerate().map(|(j, v)| j == 0 || in_key(&v.name, key)).collect();
    let locked = decode(Some(&allowed));
    let mut out = spans(&locked, vocab);
    let frame = |seconds: f64| ((seconds * SAMPLE_RATE as f64 / HOP as f64).round() as usize).min(frames);
    for span in out.iter_mut() {
        let (a, b) = (frame(span.start), frame(span.end));
        if b <= a {
            continue;
        }
        let chosen = locked[a];
        let mut counts = vec![0usize; m];
        let mut mean = vec![0.0f64; m];
        for t in a..b {
            counts[free[t]] += 1;
            for j in 0..m {
                mean[j] += obs[t * m + j] as f64;
            }
        }
        span.confidence = Some(counts[chosen] as f32 / (b - a) as f32);
        let heard = argmax(&counts.iter().map(|&c| c as f64).collect::<Vec<_>>());
        if heard != chosen {
            span.heard = Some(Guess::of(&vocab[heard].name));
        }
        let mut ranked: Vec<usize> = (1..m).filter(|&j| allowed[j] && j != chosen).collect();
        ranked.sort_by(|&x, &y| mean[y].total_cmp(&mean[x]));
        span.options = ranked.into_iter().take(3).map(|j| Guess::of(&vocab[j].name)).collect();
    }
    (out, Some(key))
}

/// The two exported models, their info and the chord vocabulary, loaded from
/// one folder (the output of tools/chords-ai/export.py).
pub struct Models {
    pub chords: crate::stems_torch::TorchModel,
    pub beats: crate::stems_torch::TorchModel,
    pub info: ModelInfo,
    pub vocab: Vec<VocabEntry>,
}

pub const MODEL_FILES: [&str; 5] = ["chords.ts.pt", "beats.ts.pt", "chord_list.json", "info.json", "NOTICE.txt"];

/// The model info and chord vocabulary, without the networks (enough to
/// decode saved probabilities again).
pub fn load_vocab(model_dir: &std::path::Path) -> Result<(ModelInfo, Vec<VocabEntry>)> {
    let info: ModelInfo = serde_json::from_slice(
        &std::fs::read(model_dir.join("info.json")).context("Cannot read the chord model info")?,
    )
    .context("Bad chord model info")?;
    let vocab = parse_vocab(
        &std::fs::read_to_string(model_dir.join("chord_list.json")).context("Cannot read the chord list")?,
    )?;
    Ok((info, vocab))
}

const PROBS_MAGIC: &[u8; 4] = b"R9P1";

/// Saved probabilities: `R9P1`, the row width (u32 LE), then f32 LE values.
pub fn write_probs(path: &std::path::Path, probs: &[f32], width: usize) -> Result<()> {
    let mut bytes = Vec::with_capacity(8 + probs.len() * 4);
    bytes.extend_from_slice(PROBS_MAGIC);
    bytes.extend_from_slice(&(width as u32).to_le_bytes());
    for p in probs {
        bytes.extend_from_slice(&p.to_le_bytes());
    }
    std::fs::write(path, bytes).context("Cannot save the chord probabilities")
}

pub fn read_probs(path: &std::path::Path, width: usize) -> Result<Vec<f32>> {
    let bytes = std::fs::read(path).context("This chart has no saved chord probabilities; listen to the song again")?;
    ensure!(bytes.len() >= 8 && &bytes[..4] == PROBS_MAGIC, "The saved chord probabilities are damaged");
    ensure!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize == width, "The chord model changed; listen to the song again");
    ensure!((bytes.len() - 8) % (4 * width) == 0, "The saved chord probabilities are damaged");
    Ok(bytes[8..].chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect())
}

impl Models {
    pub fn load(runtime_dir: &std::path::Path, model_dir: &std::path::Path, use_gpu: bool) -> Result<Self> {
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
        let (info, vocab) = load_vocab(model_dir)?;
        let load = |name: &str| {
            crate::stems_torch::TorchModel::load(runtime_dir, &model_dir.join(name), threads, use_gpu)
        };
        Ok(Self { chords: load("chords.ts.pt")?, beats: load("beats.ts.pt")?, info, vocab })
    }

    /// Decode any audio file the app reads and transcribe it.
    pub fn transcribe_file(
        &mut self,
        path: &std::path::Path,
        progress: &mut dyn FnMut(&'static str, usize, usize),
        cancel: &AtomicBool,
    ) -> Result<Analysis> {
        let mono = load_mono(path)?;
        transcribe(&mono, &mut self.chords, &mut self.beats, &self.info, &self.vocab, progress, cancel)
    }
}

/// The song as 22.05 kHz mono.
pub fn load_mono(path: &std::path::Path) -> Result<Vec<f32>> {
    let audio = crate::audio::decode_long(path)?;
    let mono = audio.mono();
    crate::audio::resample_hq(&mono, 1, audio.sample_rate, SAMPLE_RATE)
}

fn run(model: &mut dyn StemModel, chunk: &[f32], n: usize) -> Result<Vec<f32>> {
    // Both channels carry the same mono signal; the model averages them.
    let mut input = vec![0.0f32; 2 * n];
    let len = chunk.len().min(n);
    input[..len].copy_from_slice(&chunk[..len]);
    input[n..n + len].copy_from_slice(&chunk[..len]);
    let mut output = vec![0.0f32; 8 * n];
    model.forward(&input, n, &mut output)?;
    Ok(output)
}

/// Chunk starts: 120 s chunks overlapping by twice the margin; the last one
/// ends at the song's end, so no chunk holds silence (it would change the
/// network's normalisation).
fn chord_starts(len: usize, n: usize) -> Vec<usize> {
    if len <= n {
        return vec![0];
    }
    let step = n - 2 * CHORD_MARGIN;
    let mut starts: Vec<usize> = (0..len - n).step_by(step).collect();
    starts.push(len - n);
    starts
}

/// Probabilities per 512-sample frame for the whole song. Each frame comes
/// from the chunk where it is furthest from the edges. A song shorter than a
/// chunk is looped to fill it.
fn chord_probs(
    mono: &[f32],
    model: &mut dyn StemModel,
    info: &ModelInfo,
    progress: &mut dyn FnMut(&'static str, usize, usize),
    cancel: &AtomicBool,
) -> Result<Vec<f32>> {
    let n = info.chord_samples;
    let width: usize = info.heads.iter().sum();
    let frames = 1 + mono.len() / HOP;
    let mut out = vec![0.0f32; frames * width];
    let mut best = vec![-1i64; frames];
    let starts = chord_starts(mono.len(), n);
    for (i, &start) in starts.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            bail!("Cancelled");
        }
        progress("chords", i, starts.len());
        let end = (start + n).min(mono.len());
        let chunk: Vec<f32> = if end - start < n {
            mono[start..end].iter().copied().cycle().take(n).collect()
        } else {
            mono[start..end].to_vec()
        };
        let probs = run(model, &chunk, n)?;
        let first = start / HOP;
        let real = (end - start) / HOP;
        let count = (frames - first).min(real + 1).min(info.chord_frames);
        for local in 0..count {
            let distance = local.min(real.saturating_sub(local)) as i64;
            let frame = first + local;
            if distance > best[frame] {
                best[frame] = distance;
                out[frame * width..(frame + 1) * width]
                    .copy_from_slice(&probs[local * width..(local + 1) * width]);
            }
        }
    }
    progress("chords", starts.len(), starts.len());
    Ok(out)
}

/// Beat and downbeat logits per 50 fps frame, as beat_this'
/// split_predict_aggregate: chunks overlap by the border, later chunks are
/// overwritten by earlier ones.
fn beat_logits(
    mono: &[f32],
    model: &mut dyn StemModel,
    info: &ModelInfo,
    progress: &mut dyn FnMut(&'static str, usize, usize),
    cancel: &AtomicBool,
) -> Result<Vec<[f32; 2]>> {
    let (n, size) = (info.beat_samples, info.beat_frames);
    let border = BEAT_BORDER as i64;
    let frames = (1 + mono.len() / BEAT_HOP) as i64;
    let mut out = vec![[-1000.0f32; 2]; frames as usize];
    let step = size as i64 - 2 * border;
    let mut starts: Vec<i64> = (0..).map(|k| -border + k * step).take_while(|&s| s < frames - border).collect();
    if frames > step {
        if let Some(last) = starts.last_mut() {
            *last = frames - (size as i64 - border);
        }
    }
    let total = starts.len();
    for (done, &s) in starts.iter().rev().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            bail!("Cancelled");
        }
        progress("beats", done, total);
        let a = s.max(0) as usize;
        let from = (a * BEAT_HOP).min(mono.len());
        let to = (from + n).min(mono.len());
        let raw = run(model, &mono[from..to], n)?;
        // logits row j is song frame a + j
        let lo = (s + border).max(0);
        let hi = frames.min(s + size as i64 - border);
        for frame in lo..hi {
            let j = (frame - a as i64) as usize;
            if j < size {
                out[frame as usize] = [raw[2 * j], raw[2 * j + 1]];
            }
        }
    }
    progress("beats", total, total);
    Ok(out)
}

/// beat_this' minimal postprocessing: frames that are the maximum of the 7
/// around them and above 0; runs of adjacent frames become their mean.
fn peaks(logits: &[f32]) -> Vec<f64> {
    let mut frames = Vec::new();
    for i in 0..logits.len() {
        let lo = i.saturating_sub(3);
        let hi = (i + 4).min(logits.len());
        let max = logits[lo..hi].iter().copied().fold(f32::NEG_INFINITY, f32::max);
        if logits[i] > 0.0 && logits[i] == max {
            frames.push(i);
        }
    }
    let mut times = Vec::new();
    let mut group: Vec<usize> = Vec::new();
    for f in frames {
        if group.last().is_some_and(|&g| f - g > 1) {
            times.push(group.iter().sum::<usize>() as f64 / group.len() as f64 / BEAT_FPS);
            group.clear();
        }
        group.push(f);
    }
    if !group.is_empty() {
        times.push(group.iter().sum::<usize>() as f64 / group.len() as f64 / BEAT_FPS);
    }
    times
}

/// Each downbeat moved onto its nearest beat.
fn snap(downbeats: &[f64], beats: &[f64]) -> Vec<f64> {
    if beats.is_empty() {
        return downbeats.to_vec();
    }
    let mut out: Vec<f64> = downbeats
        .iter()
        .map(|d| {
            *beats
                .iter()
                .min_by(|a, b| (*a - d).abs().total_cmp(&(*b - d).abs()))
                .unwrap()
        })
        .collect();
    out.dedup();
    out
}

/// A constant tempo through the detected beats. Each beat gets its number
/// from the gap to the one before (so a breakdown without beats still counts
/// its beats), a least-squares line through (number, time) gives the tempo,
/// beats more than 60 ms off the line are dropped and the line fitted again.
/// A tempo within 0.15 BPM of a whole number is taken as that number, as songs
/// are made at whole tempos. The downbeats vote for where bars start.
pub fn fit_grid(beats: &[f64], downbeats: &[f64]) -> Grid {
    let fallback = Grid { bpm: 120.0, offset: 0.0, per_bar: 4, steady: false };
    if beats.len() < 4 {
        return fallback;
    }
    let mut gaps: Vec<f64> = beats.windows(2).map(|w| w[1] - w[0]).filter(|g| *g > 0.05).collect();
    if gaps.is_empty() {
        return fallback;
    }
    gaps.sort_by(f64::total_cmp);
    // The beat model times beats to 20 ms: average the gaps near the median.
    let median = gaps[gaps.len() / 2];
    let near: Vec<f64> = gaps.iter().copied().filter(|g| (g - median).abs() <= 0.15 * median).collect();
    let rough = near.iter().sum::<f64>() / near.len() as f64;
    // Number the beats from gap to gap; a beat too close to the last one is
    // a false beat and is left out.
    let mut points: Vec<(f64, f64)> = vec![(0.0, beats[0])];
    for &t in &beats[1..] {
        let (k, last) = points[points.len() - 1];
        let steps = ((t - last) / rough).round();
        if steps >= 1.0 {
            points.push((k + steps, t));
        }
    }
    let (mut a, mut b) = line(&points);
    for _ in 0..3 {
        // Number every beat against the line, drop the ones far off it.
        points = beats
            .iter()
            .map(|&t| (((t - a) / b).round(), t))
            .filter(|&(k, t)| (a + b * k - t).abs() <= 0.06)
            .collect();
        if points.len() < 4 {
            break;
        }
        (a, b) = line(&points);
    }
    let on_grid = beats.iter().filter(|&&t| (a + b * ((t - a) / b).round() - t).abs() <= 0.06).count();
    let steady = on_grid as f64 >= 0.8 * beats.len() as f64;
    let mut bpm = 60.0 / b;
    if !steady {
        bpm = 60.0 / rough;
    }
    if (bpm - bpm.round()).abs() <= 0.15 {
        bpm = bpm.round();
        b = 60.0 / bpm;
        a = points.iter().map(|&(k, t)| t - b * k).sum::<f64>() / points.len() as f64;
    }
    // Downbeats: the beats per bar and the phase most of them agree with.
    let numbered: Vec<i64> = downbeats.iter().map(|&d| ((d - a) / b).round() as i64).collect();
    let mut bar_gaps: Vec<i64> = numbered.windows(2).map(|w| w[1] - w[0]).filter(|g| (2..=6).contains(g)).collect();
    bar_gaps.sort();
    let per_bar: i64 = if bar_gaps.get(bar_gaps.len() / 2) == Some(&3) { 3 } else { 4 };
    let mut votes = vec![0usize; per_bar as usize];
    for k in &numbered {
        votes[k.rem_euclid(per_bar) as usize] += 1;
    }
    let phase = argmax(&votes.iter().map(|&v| v as f64).collect::<Vec<_>>()) as f64;
    let bar = b * per_bar as f64;
    let offset = (a + b * phase).rem_euclid(bar);
    Grid { bpm, offset, per_bar: per_bar as u32, steady }
}

/// The beats the chords may change on: the steady grid's beats over the
/// song, or the detected beats with the ones a breakdown left out put back.
pub fn chord_beats(grid: &Grid, beats: &[f64], duration: f64) -> Vec<f64> {
    if grid.steady && grid.bpm > 0.0 {
        let spb = 60.0 / grid.bpm;
        let first = -(grid.offset / spb).floor();
        return (0..).map(|k| grid.offset + (k as f64 - first) * spb).take_while(|&t| t < duration).filter(|&t| t > 0.0).collect();
    }
    let mut gaps: Vec<f64> = beats.windows(2).map(|w| w[1] - w[0]).filter(|g| *g > 0.05).collect();
    if gaps.is_empty() {
        return beats.to_vec();
    }
    gaps.sort_by(f64::total_cmp);
    let step = gaps[gaps.len() / 2];
    let mut out = Vec::new();
    for (i, &b) in beats.iter().enumerate() {
        if i > 0 {
            let prev = beats[i - 1];
            let missing = ((b - prev) / step).round() as i64 - 1;
            for k in 1..=missing.max(0) {
                out.push(prev + (b - prev) * k as f64 / (missing + 1) as f64);
            }
        }
        out.push(b);
    }
    out
}

/// Frame bounds of the stretches between beats: 0, each beat's frame, the end.
fn segments(beats: &[f64], frames: usize) -> Vec<usize> {
    if beats.is_empty() {
        return (0..=frames).collect(); // no beats: frame by frame
    }
    let mut bounds = vec![0usize];
    for &b in beats {
        let f = ((b * SAMPLE_RATE as f64 / HOP as f64).round() as usize).min(frames);
        if f > *bounds.last().unwrap() {
            bounds.push(f);
        }
    }
    if *bounds.last().unwrap() < frames {
        bounds.push(frames);
    }
    bounds
}

/// What each beat sounds like to the model, for finding repeats: the mean
/// of its triad and bass probabilities, scaled to length 1.
fn beat_features(probs: &[f32], width: usize, heads: &[usize; 6], bounds: &[usize]) -> Vec<Vec<f32>> {
    let size = heads[0] + heads[1];
    bounds
        .windows(2)
        .map(|w| {
            let mut f = vec![0.0f32; size];
            for t in w[0]..w[1] {
                for (k, v) in f.iter_mut().enumerate() {
                    *v += probs[t * width + k];
                }
            }
            let norm = f.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
            f.iter_mut().for_each(|v| *v /= norm);
            f
        })
        .collect()
}

/// How close two beats' surroundings must be (mean cosine over two bars
/// either side) to count as the same place in a repeat of the song's part.
const REPEAT_SIMILAR: f32 = 0.9;
const REPEAT_MOST: usize = 8;

/// The song's repeats vote together: each beat's evidence is averaged with
/// the same beat in the parts that repeat it (a chorus with each other
/// chorus), weighted by how alike their surroundings sound, so a repeat the
/// model hears less clearly gets the chord the clearer ones show. A beat
/// unlike any other keeps its own evidence.
fn with_repeats(seg_obs: &[f32], m: usize, features: &[Vec<f32>], per_bar: usize) -> Vec<f32> {
    let n = features.len();
    let reach = 2 * per_bar;
    let cos = |a: usize, b: usize| features[a].iter().zip(&features[b]).map(|(x, y)| x * y).sum::<f32>();
    let mut out = seg_obs.to_vec();
    for i in 0..n {
        let mut votes: Vec<(f32, usize)> = Vec::new();
        let mut lag = per_bar;
        while lag < n {
            for j in [i.checked_sub(lag), Some(i + lag).filter(|&j| j < n)].into_iter().flatten() {
                let (mut sum, mut count) = (0.0f32, 0usize);
                for k in 0..=2 * reach {
                    let (Some(a), Some(b)) = ((i + k).checked_sub(reach), (j + k).checked_sub(reach)) else { continue };
                    if a < n && b < n {
                        sum += cos(a, b);
                        count += 1;
                    }
                }
                if count > reach {
                    let similar = sum / count as f32;
                    if similar >= REPEAT_SIMILAR {
                        votes.push(((similar - REPEAT_SIMILAR) / (1.0 - REPEAT_SIMILAR), j));
                    }
                }
            }
            lag += per_bar;
        }
        votes.sort_by(|a, b| b.0.total_cmp(&a.0));
        votes.truncate(REPEAT_MOST);
        let total: f32 = 1.0 + votes.iter().map(|v| v.0).sum::<f32>();
        if votes.is_empty() {
            continue;
        }
        for c in 0..m {
            let mut v = seg_obs[i * m + c];
            for &(w, j) in &votes {
                v += w * seg_obs[j * m + c];
            }
            out[i * m + c] = v / total;
        }
    }
    out
}

/// Each stretch's log probability per chord: the sum over its frames.
fn sum_segments(obs: &[f32], m: usize, bounds: &[usize]) -> Vec<f32> {
    let mut out = vec![0.0f32; (bounds.len() - 1) * m];
    for (s, w) in bounds.windows(2).enumerate() {
        for t in w[0]..w[1] {
            for j in 0..m {
                out[s * m + j] += obs[t * m + j];
            }
        }
    }
    out
}

/// A chord per stretch, back to a chord per frame.
fn expand(path: &[usize], bounds: &[usize], frames: usize) -> Vec<usize> {
    let mut out = vec![0usize; frames];
    for (s, w) in bounds.windows(2).enumerate() {
        out[w[0]..w[1]].fill(path[s]);
    }
    out
}

/// Least squares `t = a + b k` over (k, t).
fn line(points: &[(f64, f64)]) -> (f64, f64) {
    let n = points.len() as f64;
    let mk = points.iter().map(|p| p.0).sum::<f64>() / n;
    let mt = points.iter().map(|p| p.1).sum::<f64>() / n;
    let sxx: f64 = points.iter().map(|p| (p.0 - mk) * (p.0 - mk)).sum();
    let sxy: f64 = points.iter().map(|p| (p.0 - mk) * (p.1 - mt)).sum();
    let b = if sxx > 0.0 { sxy / sxx } else { 0.5 };
    (mt - b * mk, b)
}

/// Log probability of every vocabulary chord in every frame (frames x m).
fn observations(probs: &[f32], width: usize, heads: &[usize; 6], vocab: &[VocabEntry]) -> Vec<f32> {
    let frames = probs.len() / width;
    let mut offsets = [0usize; 6];
    for i in 1..6 {
        offsets[i] = offsets[i - 1] + heads[i - 1];
    }
    let m = vocab.len();
    let mut out = vec![0.0f32; frames * m];
    for t in 0..frames {
        let row = &probs[t * width..(t + 1) * width];
        for (j, v) in vocab.iter().enumerate() {
            let mut lp = (row[offsets[0] + v.triad] as f64).ln();
            if v.bass >= 0 {
                lp += (row[offsets[1] + v.bass as usize] as f64).ln();
            }
            for (k, &e) in v.ext.iter().enumerate() {
                if e >= 0 {
                    lp += (row[offsets[2 + k] + e as usize] as f64).ln();
                }
            }
            out[t * m + j] = lp as f32;
        }
    }
    out
}

/// lv-chordia XHMMDecoder.decode: Viterbi over the vocabulary, a fixed
/// penalty for changing chord, starting from no chord. `allowed` limits the
/// chords it may choose.
fn viterbi(obs: &[f32], m: usize, allowed: Option<&[bool]>) -> Vec<usize> {
    let frames = obs.len() / m;
    let ok = |j: usize| allowed.is_none_or(|a| a[j]);
    let observe = |t: usize, j: usize| if ok(j) { obs[t * m + j] as f64 } else { f64::NEG_INFINITY };
    let mut score: Vec<f64> = (0..m).map(|j| if j == 0 { observe(0, 0) } else { f64::NEG_INFINITY }).collect();
    let mut back = vec![0u32; frames * m];
    let mut next = vec![0.0f64; m];
    for t in 1..frames {
        let best = argmax(&score);
        let change = score[best] - CHANGE_PENALTY;
        for j in 0..m {
            let (from, value) = if score[j] > change { (j, score[j]) } else { (best, change) };
            back[t * m + j] = from as u32;
            next[j] = value + observe(t, j);
        }
        std::mem::swap(&mut score, &mut next);
    }
    let mut path = vec![0usize; frames];
    path[frames - 1] = argmax(&score);
    for t in (1..frames).rev() {
        path[t - 1] = back[t * m + path[t]] as usize;
    }
    path
}

fn spans(path: &[usize], vocab: &[VocabEntry]) -> Vec<ChordSpan> {
    let seconds = |frame: usize| frame as f64 * HOP as f64 / SAMPLE_RATE as f64;
    let mut out = Vec::new();
    let mut start = 0;
    for t in 0..path.len() {
        if t + 1 == path.len() || path[t + 1] != path[t] {
            out.push(span(seconds(start), seconds(t + 1), &vocab[path[t]].name));
            start = t + 1;
        }
    }
    out
}

#[cfg(test)]
fn decode(probs: &[f32], width: usize, heads: &[usize; 6], vocab: &[VocabEntry]) -> Vec<ChordSpan> {
    let obs = observations(probs, width, heads, vocab);
    spans(&viterbi(&obs, vocab.len(), None), vocab)
}

/// The app's chord qualities as intervals from the root (as theory.ts).
pub fn intervals(quality: &str) -> &'static [u8] {
    match quality {
        "min" => &[0, 3, 7],
        "dim" => &[0, 3, 6],
        "aug" => &[0, 4, 8],
        "sus2" => &[0, 2, 7],
        "sus4" => &[0, 5, 7],
        "maj7" => &[0, 4, 7, 11],
        "7" => &[0, 4, 7, 10],
        "m7" => &[0, 3, 7, 10],
        "m7b5" => &[0, 3, 6, 10],
        "dim7" => &[0, 3, 6, 9],
        "7sus4" => &[0, 5, 7, 10],
        "maj9" => &[0, 4, 7, 11, 2],
        "9" => &[0, 4, 7, 10, 2],
        "m9" => &[0, 3, 7, 10, 2],
        _ => &[0, 4, 7],
    }
}

const MAJOR: [u8; 7] = [0, 2, 4, 5, 7, 9, 11];
const MINOR: [u8; 7] = [0, 2, 3, 5, 7, 8, 10];

/// The key's scale as pitch classes.
pub fn scale(key: Key) -> [u8; 7] {
    let steps = if key.minor { MINOR } else { MAJOR };
    steps.map(|s| (key.tonic + s) % 12)
}

/// Whether a chord (Harte label) belongs in the key: all its notes and its
/// bass in the scale. In a minor key the major V and the diminished vii of the
/// harmonic minor belong too.
pub fn in_key(label: &str, key: Key) -> bool {
    let (Some(root), Some(quality), bass) = parse_label(label) else {
        return false;
    };
    let pcs: Vec<u8> = intervals(&quality).iter().map(|i| (root + i) % 12).collect();
    let fits = |scale: &[u8]| pcs.iter().chain(bass.iter()).all(|pc| scale.contains(pc));
    let natural = scale(key);
    if fits(&natural) {
        return true;
    }
    if key.minor {
        let mut harmonic = natural;
        harmonic[6] = (key.tonic + 11) % 12;
        let degree = (root + 12 - key.tonic) % 12;
        return (degree == 7 || degree == 11) && fits(&harmonic);
    }
    false
}

/// The song's key from its chords: the major or minor scale that holds the
/// most chord time (each chord note counts), then the time on the key's
/// tonic chord, then the first and last chords (as songChart.ts did).
pub fn song_key(chords: &[ChordSpan]) -> Option<Key> {
    let known: Vec<(&ChordSpan, u8, &str)> = chords
        .iter()
        .filter(|c| c.end > c.start)
        .filter_map(|c| Some((c, c.root?, c.quality.as_deref()?)))
        .collect();
    if known.is_empty() {
        return None;
    }
    let mut weight = [0.0f64; 12];
    let mut time = 0.0;
    for (c, root, quality) in &known {
        time += c.end - c.start;
        for i in intervals(quality) {
            weight[((root + i) % 12) as usize] += c.end - c.start;
        }
    }
    let total: f64 = weight.iter().sum::<f64>().max(1e-9);
    let home = |key: Key, root: u8, quality: &str| {
        root == key.tonic
            && if key.minor {
                matches!(quality, "min" | "m7" | "m9")
            } else {
                matches!(quality, "maj" | "maj7" | "7" | "9" | "maj9" | "sus2" | "sus4")
            }
    };
    let (first, last) = (known[0], known[known.len() - 1]);
    let mut best: Option<(Key, f64)> = None;
    for minor in [false, true] {
        for tonic in 0..12u8 {
            let key = Key { tonic, minor };
            let notes = scale(key);
            let inside: f64 = notes.iter().map(|&pc| weight[pc as usize]).sum();
            let on_home: f64 = known.iter().filter(|(_, r, q)| home(key, *r, q)).map(|(c, _, _)| c.end - c.start).sum();
            let ends = [first, last].iter().filter(|(_, r, q)| home(key, *r, q)).count() as f64 * 0.05;
            let score = inside / total + 0.5 * on_home / time + ends;
            if best.is_none_or(|(_, s)| score > s + 1e-9) {
                best = Some((key, score));
            }
        }
    }
    best.map(|(k, _)| k)
}

fn argmax(values: &[f64]) -> usize {
    let mut best = 0;
    for (i, v) in values.iter().enumerate() {
        if *v > values[best] {
            best = i;
        }
    }
    best
}

fn span(start: f64, end: f64, label: &str) -> ChordSpan {
    let (root, quality, bass) = parse_label(label);
    ChordSpan { start, end, label: label.to_string(), root, quality, bass, ..Default::default() }
}

fn pitch_class(name: &str) -> Option<u8> {
    let mut chars = name.chars();
    let base: i32 = match chars.next()? {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let shift: i32 = chars.map(|c| match c {
        '#' => 1,
        'b' => -1,
        _ => 0,
    }).sum();
    Some((base + shift).rem_euclid(12) as u8)
}

/// `Bb:min7/b7` -> (root 10, "m7", bass Some(8)). The app's engine knows no
/// 11th or 13th chords; they play as dominant 9ths.
pub fn parse_label(label: &str) -> (Option<u8>, Option<String>, Option<u8>) {
    let Some((root, rest)) = label.split_once(':') else {
        return (None, None, None);
    };
    let Some(root) = pitch_class(root) else {
        return (None, None, None);
    };
    let (kind, inversion) = match rest.split_once('/') {
        Some((k, i)) => (k, Some(i)),
        None => (rest, None),
    };
    let quality = match kind {
        "maj" => "maj",
        "min" => "min",
        "7" => "7",
        "maj7" => "maj7",
        "min7" => "m7",
        "9" | "11" | "13" => "9",
        "maj9" => "maj9",
        "min9" => "m9",
        "aug" => "aug",
        "dim" => "dim",
        "dim7" => "dim7",
        "hdim7" => "m7b5",
        "sus2" => "sus2",
        "sus4" => "sus4",
        "sus4(b7)" => "7sus4",
        _ => "maj",
    };
    let interval = inversion.and_then(|i| match i {
        "2" => Some(2),
        "b3" => Some(3),
        "3" => Some(4),
        "4" => Some(5),
        "5" => Some(7),
        "b7" => Some(10),
        "7" => Some(11),
        _ => None,
    });
    let bass = interval.map(|i| ((root as i32 + i) % 12) as u8);
    (Some(root), Some(quality.to_string()), bass)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// R9_CHORDS_DIR=dist R9_CHORDS_SONG=song.wav cargo test -p samplevault-library --lib chord_ai::tests::real -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_models_on_a_real_song() {
        let dir = std::path::PathBuf::from(std::env::var("R9_CHORDS_DIR").expect("R9_CHORDS_DIR"));
        let song = std::path::PathBuf::from(std::env::var("R9_CHORDS_SONG").expect("R9_CHORDS_SONG"));
        let runtime = dirs_runtime();
        let started = std::time::Instant::now();
        let mut models = Models::load(&runtime, &dir, true).unwrap();
        let analysis = models.transcribe_file(&song, &mut |_, _, _| {}, &AtomicBool::new(false)).unwrap();
        for c in decode(&analysis.probs, 100, &models.info.heads, &models.vocab).iter().take(25) {
            eprint!("{:.1} {} | ", c.start, c.label);
        }
        eprintln!();
        let out = analysis.transcript;
        eprintln!("grid {:?} key {:?}", out.grid, out.key);
        let unsure = out.chords.iter().filter(|c| c.confidence.is_some_and(|x| x < 0.6) || c.heard.is_some()).count();
        eprintln!("{} chords, {} to check", out.chords.len(), unsure);
        eprintln!("{:.1}s, {:.0} bpm, {} beats, {} downbeats", started.elapsed().as_secs_f64(), out.bpm, out.beats.len(), out.downbeats.len());
        let json = serde_json::to_string(&out).unwrap();
        if let Ok(path) = std::env::var("R9_CHORDS_OUT") {
            std::fs::write(path, json).unwrap();
        }
        for c in out.chords.iter().take(12) {
            eprintln!("{:7.2} {:7.2} {}", c.start, c.end, c.label);
        }
    }

    /// R9_CHART=chart.json cargo test -p samplevault-library --lib chord_ai::tests::saved -- --ignored --nocapture
    #[test]
    #[ignore]
    fn saved_chart_grid_and_key() {
        let chart: serde_json::Value = serde_json::from_slice(&std::fs::read(std::env::var("R9_CHART").expect("R9_CHART")).unwrap()).unwrap();
        let mut t: Transcript = serde_json::from_value(chart["transcript"].clone()).unwrap();
        t.grid = None;
        t.key = None;
        t.fill_in();
        eprintln!("grid {:?} key {:?}", t.grid, t.key);
    }

    /// R9_CHART=chart.json R9_CHORDS_DIR=model cargo test -p samplevault-library --lib chord_ai::tests::repeats -- --ignored --nocapture
    #[test]
    #[ignore]
    fn repeats_on_a_saved_chart() {
        let chart_path = std::path::PathBuf::from(std::env::var("R9_CHART").expect("R9_CHART"));
        let chart: serde_json::Value = serde_json::from_slice(&std::fs::read(&chart_path).unwrap()).unwrap();
        let t: Transcript = serde_json::from_value(chart["transcript"].clone()).unwrap();
        let (info, vocab) = load_vocab(std::path::Path::new(&std::env::var("R9_CHORDS_DIR").unwrap())).unwrap();
        let probs = read_probs(&chart_path.with_extension("probs"), info.heads.iter().sum()).unwrap();
        let grid = t.grid.unwrap();
        let beats = chord_beats(&grid, &t.beats, t.duration);
        let spb = 60.0 / grid.bpm;
        for per_bar in [0usize, 4] {
            let (chords, key) = decode_song(&probs, &info.heads, &vocab, t.key, &beats, per_bar);
            // label per bar-beat, and changes off the bar line
            let off: Vec<String> = chords.iter().filter(|c| c.start > 0.0).filter_map(|c| {
                let beat = ((c.start - grid.offset) / spb).round() as i64;
                (beat.rem_euclid(grid.per_bar as i64) != 0).then(|| format!("{:.1}:{}", c.start, c.label))
            }).collect();
            let mut labels = std::collections::BTreeMap::<String, usize>::new();
            for c in &chords { *labels.entry(c.label.clone()).or_default() += 1; }
            eprintln!("repeats {} key {:?}: {} chords, {} off the bar line {:?}", per_bar > 0, key, chords.len(), off.len(), &off[..off.len().min(12)]);
            eprintln!("  {:?}", labels);
            eprintln!("  {}", chords.iter().take(60).map(|c| format!("{:.1}:{}", c.start, c.label)).collect::<Vec<_>>().join(" "));
        }
    }

    fn dirs_runtime() -> std::path::PathBuf {
        std::path::PathBuf::from(std::env::var("HOME").unwrap())
            .join("Library/Application Support/studio.samplevault.desktop/optional-features/stems/runtime")
    }

    #[test]
    fn labels_become_root_quality_and_bass() {
        assert_eq!(parse_label("N"), (None, None, None));
        assert_eq!(parse_label("Bb:min7"), (Some(10), Some("m7".into()), None));
        assert_eq!(parse_label("C:maj/5"), (Some(0), Some("maj".into()), Some(7)));
        assert_eq!(parse_label("A:min/b3"), (Some(9), Some("min".into()), Some(0)));
        assert_eq!(parse_label("C#:hdim7"), (Some(1), Some("m7b5".into()), None));
        assert_eq!(parse_label("G:sus4(b7)"), (Some(7), Some("7sus4".into()), None));
    }

    #[test]
    fn peaks_are_local_maxima_above_zero_and_runs_merge() {
        let mut logits = vec![-5.0f32; 100];
        logits[10] = 2.0;
        logits[40] = 1.0;
        logits[41] = 1.0; // a flat top: one beat at its middle
        logits[70] = -0.5; // below zero: not a beat
        assert_eq!(peaks(&logits), vec![10.0 / 50.0, 40.5 / 50.0]);
    }

    #[test]
    fn downbeats_snap_to_beats() {
        assert_eq!(snap(&[0.98, 2.03], &[0.0, 0.5, 1.0, 1.5, 2.0]), vec![1.0, 2.0]);
    }

    /// 160 BPM from 0.31 s, bars from beat 2, beats on a 20 ms grid (as the
    /// beat model gives them), an 8 s breakdown without beats, a few missed.
    #[test]
    fn the_grid_keeps_the_tempo_through_a_breakdown() {
        let spb = 60.0 / 160.0;
        let at = |k: i64| 0.31 + spb * k as f64;
        let mut beats = Vec::new();
        for k in 0..520i64 {
            let t = at(k);
            if (60.0..68.0).contains(&t) || k % 37 == 5 {
                continue;
            }
            beats.push((t * 50.0).round() / 50.0);
        }
        let downbeats: Vec<f64> = beats.iter().copied().filter(|&t| (((t - 0.31) / spb).round() as i64 - 2) % 4 == 0).collect();
        let grid = fit_grid(&beats, &downbeats);
        assert_eq!(grid.bpm, 160.0);
        assert_eq!(grid.per_bar, 4);
        assert!(grid.steady);
        // the first downbeat is beat 2 = 1.06 s, within the first bar (1.5 s)
        assert!((grid.offset - at(2)).abs() < 0.012, "{}", grid.offset);
        // a beat after the breakdown is still on the grid
        let late = at(400);
        let k = ((late - grid.offset) / spb).round();
        assert!((grid.offset + k * spb - late).abs() < 0.012);
    }

    #[test]
    fn an_odd_tempo_is_kept() {
        let beats: Vec<f64> = (0..300).map(|k| 0.2 + k as f64 * 60.0 / 127.5).collect();
        let grid = fit_grid(&beats, &[0.2]);
        assert!((grid.bpm - 127.5).abs() < 0.01, "{}", grid.bpm);
        assert!((grid.offset - 0.2).abs() < 1e-6);
        // a band speeding up from 120 to 132 is not steady
        let mut t = 0.0;
        let drifting: Vec<f64> = (0..400).map(|k| { t += 60.0 / (120.0 + 12.0 * k as f64 / 400.0); t }).collect();
        assert!(!fit_grid(&drifting, &[]).steady);
    }

    #[test]
    fn chords_in_and_out_of_the_key() {
        let c = Key { tonic: 0, minor: false };
        let am = Key { tonic: 9, minor: true };
        for label in ["C:maj", "A:min7", "G:7", "F:maj7", "C:maj/5", "D:min9", "B:hdim7", "G:sus4"] {
            assert!(in_key(label, c), "{label}");
        }
        for label in ["E:maj", "D:maj", "Bb:maj", "C:maj/b7", "A:maj"] {
            assert!(!in_key(label, c), "{label}");
        }
        // A minor: the major V and the leading-tone diminished come from harmonic minor
        assert!(in_key("E:maj", am) && in_key("E:7", am) && in_key("G#:dim7", am));
        assert!(!in_key("D:maj", am) && !in_key("N", am));
    }

    fn chord(label: &str, start: f64, end: f64) -> ChordSpan {
        span(start, end, label)
    }

    #[test]
    fn the_key_comes_from_the_chords() {
        // Everything (Dabin): C F Am G, C/G - C major
        let song = [chord("C:maj", 0.0, 4.0), chord("F:maj", 4.0, 6.0), chord("A:min", 6.0, 8.0), chord("C:maj/5", 8.0, 9.0), chord("G:maj", 9.0, 10.0), chord("C:maj", 10.0, 12.0)];
        assert_eq!(song_key(&song), Some(Key { tonic: 0, minor: false }));
        let minor = [chord("A:min", 0.0, 4.0), chord("F:maj", 4.0, 6.0), chord("C:maj", 6.0, 8.0), chord("G:maj", 8.0, 10.0), chord("A:min", 10.0, 12.0)];
        assert_eq!(song_key(&minor), Some(Key { tonic: 9, minor: true }));
        assert_eq!(song_key(&[chord("N", 0.0, 1.0)]), None);
    }

    #[test]
    fn the_key_lock_replaces_a_chord_out_of_key_and_flags_it() {
        // C major with a stretch the model hears as D major (out of the key).
        let vocab = parse_vocab(r#"[["N",0,0,-1,-1,-1,-1],["C:maj",1,1,0,0,0,0],["A:min",22,10,0,0,0,0],["D:maj",3,3,0,0,0,0]]"#).unwrap();
        let heads = [73usize, 13, 4, 4, 3, 3];
        let width = 100;
        let mut frames = vec![1usize; 60];
        frames.extend(vec![3usize; 30]); // D major: out of C major
        frames.extend(vec![1usize; 60]);
        let mut probs = vec![1e-4f32; frames.len() * width];
        for (t, &which) in frames.iter().enumerate() {
            let row = &mut probs[t * width..(t + 1) * width];
            let (triad, bass) = [(0, 0), (1, 1), (22, 10), (3, 3)][which];
            row[triad] = 0.9;
            row[73 + bass] = 0.9;
            if which == 3 {
                row[22] = 0.05; // A minor: second best
                row[73 + 10] = 0.05;
            }
            for head in [86, 90, 94, 97] {
                row[head] = 0.9;
            }
        }
        let (free, _) = decode_song(&probs, &heads, &vocab[..], Some(Key { tonic: 2, minor: false }), &[], 0);
        assert!(free.iter().any(|c| c.label == "D:maj"));
        let (locked, key) = decode_song(&probs, &heads, &vocab[..], None, &[], 0);
        assert_eq!(key, Some(Key { tonic: 0, minor: false }));
        assert!(locked.iter().all(|c| c.label != "D:maj"), "{locked:?}");
        let flagged = locked.iter().find(|c| c.heard.is_some()).expect("a flagged chord");
        assert_eq!(flagged.heard.as_ref().unwrap().label, "D:maj");
        assert!(flagged.confidence.unwrap() < 0.5);
        let sure = locked.iter().find(|c| c.label == "C:maj").unwrap();
        assert_eq!(sure.confidence, Some(1.0));
        assert!(sure.heard.is_none());
        assert!(sure.options.iter().all(|o| o.label != "D:maj" && o.label != "C:maj"));
    }

    #[test]
    fn chords_change_on_the_beat() {
        // A minor starts 3 frames after a beat: with beats, the change moves onto it.
        let mut frames = vec![1usize; 43];
        frames.extend(vec![2usize; 43]);
        let probs = probs(&frames);
        let beat = 40.0 * 512.0 / 22050.0;
        let (spans, _) = decode_song(&probs, &[73, 13, 4, 4, 3, 3], &vocab(), Some(Key { tonic: 0, minor: false }), &[beat], 4);
        let am = spans.iter().find(|c| c.label == "A:min").unwrap();
        assert!((am.start - beat).abs() < 1e-9, "{}", am.start);
        let grid = Grid { bpm: 120.0, offset: 0.2, per_bar: 4, steady: true };
        assert_eq!(chord_beats(&grid, &[], 1.3), vec![0.2, 0.7, 1.2]);
        let loose = Grid { steady: false, ..grid };
        assert_eq!(chord_beats(&loose, &[0.0, 0.5, 1.0, 2.5], 3.0), vec![0.0, 0.5, 1.0, 1.5, 2.0, 2.5]);
    }

    #[test]
    fn repeats_vote_together() {
        // A two-chord, eight-beat loop heard 6 times; in one repeat the model
        // hears beat 3 as the other chord. The repeats outvote it.
        let m = 2;
        let mut feats = Vec::new();
        let mut obs = Vec::new();
        for rep in 0..6 {
            for beat in 0..8 {
                let chord = if beat < 4 { 0 } else { 1 };
                let heard = if rep == 2 && beat == 3 { 1 - chord } else { chord };
                feats.push(if chord == 0 { vec![1.0f32, 0.0] } else { vec![0.0, 1.0] });
                obs.extend(if heard == 0 { [-1.0f32, -3.0] } else { [-3.0, -1.0] });
            }
        }
        let out = with_repeats(&obs, m, &feats, 4);
        let i = 2 * 8 + 3;
        assert!(out[i * m] > out[i * m + 1], "{:?}", &out[i * m..i * m + 2]);
        // a beat unlike any other keeps its evidence
        let lone = with_repeats(&obs[..8 * m], m, &feats[..8], 4);
        assert_eq!(lone[..], obs[..8 * m]);
    }

    #[test]
    fn probabilities_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.probs");
        write_probs(&path, &[0.5, 0.25, 1.0, 0.0], 2).unwrap();
        assert_eq!(read_probs(&path, 2).unwrap(), vec![0.5, 0.25, 1.0, 0.0]);
        assert!(read_probs(&path, 3).is_err());
    }

    #[test]
    fn chunks_cover_the_song_and_the_last_ends_at_its_end() {
        let n = 120 * SAMPLE_RATE as usize;
        assert_eq!(chord_starts(n / 2, n), vec![0]);
        let len = 300 * SAMPLE_RATE as usize;
        let starts = chord_starts(len, n);
        assert_eq!(starts[0], 0);
        assert_eq!(*starts.last().unwrap() + n, len);
        assert!(starts.windows(2).all(|w| w[1] - w[0] <= n - 2 * CHORD_MARGIN));
    }

    fn vocab() -> Vec<VocabEntry> {
        // N, C:maj (triad 1, bass 1), A:min (triad 10+12, bass 10)
        parse_vocab(r#"[["N",0,0,-1,-1,-1,-1],["C:maj",1,1,0,0,0,0],["A:min",22,10,0,0,0,0]]"#).unwrap()
    }

    fn probs(frames: &[usize]) -> Vec<f32> {
        // frame i favours vocab entry frames[i]
        let heads = [73usize, 13, 4, 4, 3, 3];
        let width: usize = heads.iter().sum();
        let mut out = vec![0.0f32; frames.len() * width];
        for (t, &which) in frames.iter().enumerate() {
            let row = &mut out[t * width..(t + 1) * width];
            for v in row.iter_mut() {
                *v = 1e-4;
            }
            let (triad, bass) = [(0, 0), (1, 1), (22, 10)][which];
            row[triad] = 0.9;
            row[73 + bass] = 0.9;
            for head in [86, 90, 94, 97] {
                row[head] = 0.9;
            }
        }
        out
    }

    #[test]
    fn decoding_finds_the_chords_and_ignores_a_one_frame_blip() {
        let mut frames = vec![1usize; 40];
        frames.extend(vec![2usize; 40]);
        frames[20] = 2; // one frame of A minor inside C: too short to change for
        let spans = decode(&probs(&frames), 100, &[73, 13, 4, 4, 3, 3], &vocab());
        let names: Vec<&str> = spans.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(names, vec!["N", "C:maj", "A:min"]);
        assert_eq!(spans[2].root, Some(9));
        assert!((spans[2].start - 40.0 * 512.0 / 22050.0).abs() < 1e-9);
    }

    struct Fake {
        calls: usize,
        frames: usize,
        width: usize,
    }

    impl StemModel for Fake {
        fn forward(&mut self, input: &[f32], n: usize, output: &mut [f32]) -> Result<()> {
            assert_eq!(input.len(), 2 * n);
            assert_eq!(&input[..n], &input[n..]); // both channels the same
            self.calls += 1;
            for t in 0..self.frames {
                for k in 0..self.width {
                    output[t * self.width + k] = if self.width == 2 { 5.0 * ((t % 25 == 0) as i32 as f32) - 1.0 } else { 0.01 };
                }
            }
            Ok(())
        }
    }

    #[test]
    fn a_whole_song_is_covered() {
        let info = ModelInfo {
            chord_samples: 120 * 22050,
            chord_frames: 1 + 120 * 22050 / 512,
            heads: [73, 13, 4, 4, 3, 3],
            beat_samples: 1499 * 441,
            beat_frames: 1500,
            sample_rate: 22050,
        };
        let song = vec![0.1f32; 200 * 22050];
        let mut chords = Fake { calls: 0, frames: info.chord_frames, width: 100 };
        let mut beats = Fake { calls: 0, frames: 1500, width: 2 };
        let mut stages = Vec::new();
        let out = transcribe(&song, &mut chords, &mut beats, &info, &vocab(), &mut |s, d, t| stages.push((s, d, t)), &AtomicBool::new(false)).unwrap().transcript;
        assert_eq!(chords.calls, 2); // 0-120 s and 80-200 s
        assert!(beats.calls >= 7);
        assert!((out.duration - 200.0).abs() < 1e-6);
        assert!((out.bpm - 120.0).abs() < 1.0, "{}", out.bpm); // a peak every 25 frames at 50 fps
        assert!(out.chords.last().unwrap().end >= 199.9);
        assert!(stages.contains(&("chords", 2, 2)));
    }
}
