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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Transcript {
    pub duration: f64,
    pub bpm: f64,
    pub beats: Vec<f64>,
    pub downbeats: Vec<f64>,
    pub chords: Vec<ChordSpan>,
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
) -> Result<Transcript> {
    ensure!(info.sample_rate == SAMPLE_RATE, "The chord models expect 22.05 kHz audio");
    ensure!(mono.len() >= SAMPLE_RATE as usize, "The song is shorter than a second");
    let probs = chord_probs(mono, chords, info, progress, cancel)?;
    let logits = beat_logits(mono, beats, info, progress, cancel)?;
    let beat_times = peaks(&logits.iter().map(|f| f[0]).collect::<Vec<_>>());
    let downbeats = snap(&peaks(&logits.iter().map(|f| f[1]).collect::<Vec<_>>()), &beat_times);
    let width: usize = info.heads.iter().sum();
    let chords = decode(&probs, width, &info.heads, vocab);
    Ok(Transcript {
        duration: mono.len() as f64 / SAMPLE_RATE as f64,
        bpm: bpm(&beat_times),
        beats: beat_times,
        downbeats,
        chords,
    })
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

impl Models {
    pub fn load(runtime_dir: &std::path::Path, model_dir: &std::path::Path, use_gpu: bool) -> Result<Self> {
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
        let info: ModelInfo = serde_json::from_slice(
            &std::fs::read(model_dir.join("info.json")).context("Cannot read the chord model info")?,
        )
        .context("Bad chord model info")?;
        let vocab = parse_vocab(
            &std::fs::read_to_string(model_dir.join("chord_list.json")).context("Cannot read the chord list")?,
        )?;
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
    ) -> Result<Transcript> {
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

fn bpm(beats: &[f64]) -> f64 {
    let mut gaps: Vec<f64> = beats.windows(2).map(|w| w[1] - w[0]).filter(|g| *g > 0.0).collect();
    if gaps.is_empty() {
        return 0.0;
    }
    gaps.sort_by(f64::total_cmp);
    60.0 / gaps[gaps.len() / 2]
}

/// lv-chordia XHMMDecoder.decode: Viterbi over the vocabulary, a fixed
/// penalty for changing chord, starting from no chord.
fn decode(probs: &[f32], width: usize, heads: &[usize; 6], vocab: &[VocabEntry]) -> Vec<ChordSpan> {
    let frames = probs.len() / width;
    if frames == 0 || vocab.is_empty() {
        return Vec::new();
    }
    let mut offsets = [0usize; 6];
    for i in 1..6 {
        offsets[i] = offsets[i - 1] + heads[i - 1];
    }
    let observe = |t: usize, v: &VocabEntry| -> f64 {
        let row = &probs[t * width..(t + 1) * width];
        let mut lp = (row[offsets[0] + v.triad] as f64).ln();
        if v.bass >= 0 {
            lp += (row[offsets[1] + v.bass as usize] as f64).ln();
        }
        for (k, &e) in v.ext.iter().enumerate() {
            if e >= 0 {
                lp += (row[offsets[2 + k] + e as usize] as f64).ln();
            }
        }
        lp
    };
    let m = vocab.len();
    let mut score: Vec<f64> = (0..m).map(|j| if j == 0 { observe(0, &vocab[0]) } else { f64::NEG_INFINITY }).collect();
    let mut back = vec![0u32; frames * m];
    let mut next = vec![0.0f64; m];
    for t in 1..frames {
        let best = argmax(&score);
        let change = score[best] - CHANGE_PENALTY;
        for j in 0..m {
            let (from, value) = if score[j] > change { (j, score[j]) } else { (best, change) };
            back[t * m + j] = from as u32;
            next[j] = value + observe(t, &vocab[j]);
        }
        std::mem::swap(&mut score, &mut next);
    }
    let mut path = vec![0usize; frames];
    path[frames - 1] = argmax(&score);
    for t in (1..frames).rev() {
        path[t - 1] = back[t * m + path[t]] as usize;
    }
    let seconds = |frame: usize| frame as f64 * HOP as f64 / SAMPLE_RATE as f64;
    let mut spans = Vec::new();
    let mut start = 0;
    for t in 0..frames {
        if t + 1 == frames || path[t + 1] != path[t] {
            spans.push(span(seconds(start), seconds(t + 1), &vocab[path[t]].name));
            start = t + 1;
        }
    }
    spans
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
    ChordSpan { start, end, label: label.to_string(), root, quality, bass }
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
        let out = models.transcribe_file(&song, &mut |_, _, _| {}, &AtomicBool::new(false)).unwrap();
        eprintln!("{:.1}s, {:.0} bpm, {} beats, {} downbeats", started.elapsed().as_secs_f64(), out.bpm, out.beats.len(), out.downbeats.len());
        let json = serde_json::to_string(&out).unwrap();
        if let Ok(path) = std::env::var("R9_CHORDS_OUT") {
            std::fs::write(path, json).unwrap();
        }
        for c in out.chords.iter().take(12) {
            eprintln!("{:7.2} {:7.2} {}", c.start, c.end, c.label);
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
        assert!((bpm(&[0.0, 0.5, 1.0, 1.5]) - 120.0).abs() < 1e-9);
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
        let out = transcribe(&song, &mut chords, &mut beats, &info, &vocab(), &mut |s, d, t| stages.push((s, d, t)), &AtomicBool::new(false)).unwrap();
        assert_eq!(chords.calls, 2); // 0-120 s and 80-200 s
        assert!(beats.calls >= 7);
        assert!((out.duration - 200.0).abs() < 1e-6);
        assert!((out.bpm - 120.0).abs() < 1.0, "{}", out.bpm); // a peak every 25 frames at 50 fps
        assert!(out.chords.last().unwrap().end >= 199.9);
        assert!(stages.contains(&("chords", 2, 2)));
    }
}
