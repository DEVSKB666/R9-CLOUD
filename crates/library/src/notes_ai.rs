//! The notes a song plays: Spotify's Basic Pitch (ICASSP 2022, Apache-2.0,
//! see models/basic-pitch/NOTICE.txt) run with tract, and its note
//! extraction (basic_pitch/note_creation.py) ported step for step.
//!
//! The model is small (230 kB) and ships inside the app: nothing to download.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BinaryHeap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use tract_onnx::prelude::*;

pub const SAMPLE_RATE: u32 = 22_050;
const MODEL: &[u8] = include_bytes!("../models/basic-pitch/nmp.onnx");
const HOP: usize = 256;
const WINDOW: usize = 2 * SAMPLE_RATE as usize - HOP; // 43844
const WINDOW_FRAMES: usize = 172;
const OVERLAP_FRAMES: usize = 30;
const OVERLAP: usize = OVERLAP_FRAMES * HOP; // 7680
const STRIDE: usize = WINDOW - OVERLAP; // 36164
const KEYS: usize = 88;
const MIDI_OFFSET: u8 = 21;
/// Basic Pitch's defaults (inference.py).
const ONSET_THRESHOLD: f32 = 0.5;
const FRAME_THRESHOLD: f32 = 0.3;
const MIN_NOTE_FRAMES: usize = 11; // 127.7 ms
const ENERGY_TOL: usize = 11;

/// One note: seconds, MIDI pitch, loudness 0..1.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub start: f64,
    pub end: f64,
    pub pitch: u8,
    pub velocity: f32,
}

/// The model's frame outputs: `frames` and `onsets`, [n][88].
pub struct Posteriors {
    pub frames: Vec<f32>,
    pub onsets: Vec<f32>,
    pub n: usize,
}

type Plan = Arc<TypedSimplePlan>;

fn plan() -> Result<&'static Mutex<Plan>> {
    static PLAN: OnceLock<Mutex<Plan>> = OnceLock::new();
    if let Some(p) = PLAN.get() {
        return Ok(p);
    }
    let plan = tract_onnx::onnx()
        .model_for_read(&mut std::io::Cursor::new(MODEL))
        .context("Cannot read the note model")?
        .with_input_fact(0, f32::fact([1, WINDOW, 1]).into())?
        .into_optimized()?
        .into_runnable()?;
    Ok(PLAN.get_or_init(|| Mutex::new(plan)))
}

/// Run the model over mono 22.05 kHz audio, window by window as Basic Pitch
/// does (half an overlap of silence first, 15 frames trimmed each side).
pub fn posteriors(mono: &[f32], progress: &mut dyn FnMut(usize, usize), cancel: &AtomicBool) -> Result<Posteriors> {
    let plan = plan()?.lock().unwrap_or_else(|e| e.into_inner());
    let mut padded = vec![0.0f32; OVERLAP / 2];
    padded.extend_from_slice(mono);
    let starts: Vec<usize> = (0..padded.len()).step_by(STRIDE).collect();
    let keep = WINDOW_FRAMES - OVERLAP_FRAMES;
    let mut frames = Vec::with_capacity(starts.len() * keep * KEYS);
    let mut onsets = Vec::with_capacity(starts.len() * keep * KEYS);
    for (w, &start) in starts.iter().enumerate() {
        anyhow::ensure!(!cancel.load(Ordering::Relaxed), "Cancelled");
        progress(w, starts.len());
        let mut window = vec![0.0f32; WINDOW];
        let end = (start + WINDOW).min(padded.len());
        window[..end - start].copy_from_slice(&padded[start..end]);
        let input: Tensor = tract_ndarray::Array3::from_shape_vec((1, WINDOW, 1), window)?.into();
        let out = plan.run(tvec!(input.into()))?;
        // Outputs in graph order: contour (264), note (88), onset (88);
        // find note and onset by name order as the ONNX file lists them.
        let (note, onset) = note_and_onset(&out)?;
        let trim = OVERLAP_FRAMES / 2;
        frames.extend_from_slice(&note[trim * KEYS..(WINDOW_FRAMES - trim) * KEYS]);
        onsets.extend_from_slice(&onset[trim * KEYS..(WINDOW_FRAMES - trim) * KEYS]);
    }
    progress(starts.len(), starts.len());
    let n = ((mono.len() as f64 * (SAMPLE_RATE as usize / HOP) as f64 / SAMPLE_RATE as f64).floor() as usize)
        .min(frames.len() / KEYS);
    frames.truncate(n * KEYS);
    onsets.truncate(n * KEYS);
    Ok(Posteriors { frames, onsets, n })
}

/// The ONNX outputs are StatefulPartitionedCall:2 (onset), :1 (note), :0
/// (contour), in that order in the file (see nmp.onnx).
fn note_and_onset(out: &TVec<TValue>) -> Result<(Vec<f32>, Vec<f32>)> {
    let mut by_width: Vec<Vec<f32>> = Vec::new();
    for t in out.iter() {
        let view = t.to_plain_array_view::<f32>()?;
        if view.shape().last() == Some(&KEYS) {
            by_width.push(view.iter().copied().collect());
        }
    }
    anyhow::ensure!(by_width.len() == 2, "The note model gave unexpected outputs");
    let onset = by_width.remove(0);
    let note = by_width.remove(0);
    Ok((note, onset))
}

/// Seconds at the start of output frame `i`: windows step by STRIDE samples
/// but keep 142 frames of 256, so time is counted per window.
pub fn frame_time(i: usize) -> f64 {
    let keep = WINDOW_FRAMES - OVERLAP_FRAMES;
    ((i / keep) * STRIDE + (i % keep) * HOP) as f64 / SAMPLE_RATE as f64
}

/// Basic Pitch's output_to_notes_polyphonic (infer_onsets and the melodia
/// trick on, its default thresholds): (start frame, end frame, MIDI, amp).
pub fn extract(p: &Posteriors) -> Vec<(usize, usize, u8, f32)> {
    let (n, frames) = (p.n, &p.frames);
    if n < 3 {
        return Vec::new();
    }
    let at = |t: usize, f: usize| t * KEYS + f;
    // Inferred onsets: where the frames rise, scaled to the onsets' peak
    // (in f64, as numpy does it, so peaks tie-break the same way).
    let mut onsets: Vec<f64> = p.onsets.iter().map(|&v| v as f64).collect();
    let mut diff = vec![0.0f64; n * KEYS];
    for t in 2..n {
        for f in 0..KEYS {
            let d1 = frames[at(t, f)] as f64 - frames[at(t - 1, f)] as f64;
            let d2 = frames[at(t, f)] as f64 - frames[at(t - 2, f)] as f64;
            diff[at(t, f)] = d1.min(d2).max(0.0);
        }
    }
    let max_onset = onsets.iter().copied().fold(0.0f64, f64::max);
    let max_diff = diff.iter().copied().fold(0.0f64, f64::max);
    if max_diff > 0.0 {
        for (o, d) in onsets.iter_mut().zip(&diff) {
            *o = o.max(max_onset * d / max_diff);
        }
    }
    let mut remaining = frames.clone();
    let mut notes = Vec::new();
    // Onset peaks in time, latest first (then highest key first).
    let mut peaks = Vec::new();
    for t in 1..n - 1 {
        for f in 0..KEYS {
            let v = onsets[at(t, f)];
            if v >= ONSET_THRESHOLD as f64 && v > onsets[at(t - 1, f)] && v > onsets[at(t + 1, f)] {
                peaks.push((t, f));
            }
        }
    }
    let clear = |remaining: &mut Vec<f32>, t: usize, f: usize| {
        remaining[at(t, f)] = 0.0;
        if f + 1 < KEYS {
            remaining[at(t, f + 1)] = 0.0;
        }
        if f > 0 {
            remaining[at(t, f - 1)] = 0.0;
        }
    };
    for &(t0, f) in peaks.iter().rev() {
        if t0 >= n - 1 {
            continue;
        }
        let (mut i, mut k) = (t0 + 1, 0);
        while i < n - 1 && k < ENERGY_TOL {
            if remaining[at(i, f)] < FRAME_THRESHOLD {
                k += 1;
            } else {
                k = 0;
            }
            i += 1;
        }
        i -= k;
        if i - t0 <= MIN_NOTE_FRAMES {
            continue;
        }
        for t in t0..i {
            clear(&mut remaining, t, f);
        }
        let amp = (t0..i).map(|t| frames[at(t, f)]).sum::<f32>() / (i - t0) as f32;
        notes.push((t0, i, f as u8 + MIDI_OFFSET, amp));
    }
    // The melodia trick: notes the onsets missed, from the loudest energy
    // left, followed both ways. A heap of what is above the threshold stands
    // in for argmax over the whole grid (entries go stale when zeroed).
    let mut heap: BinaryHeap<(u32, usize)> = remaining
        .iter()
        .enumerate()
        .filter(|(_, &v)| v > FRAME_THRESHOLD)
        .map(|(i, &v)| (v.to_bits(), i))
        .collect();
    while let Some((bits, idx)) = heap.pop() {
        if remaining[idx].to_bits() != bits || remaining[idx] <= FRAME_THRESHOLD {
            continue;
        }
        let (mid, f) = (idx / KEYS, idx % KEYS);
        remaining[idx] = 0.0;
        let (mut i, mut k) = (mid + 1, 0);
        while i < n - 1 && k < ENERGY_TOL {
            if remaining[at(i, f)] < FRAME_THRESHOLD {
                k += 1;
            } else {
                k = 0;
            }
            clear(&mut remaining, i, f);
            i += 1;
        }
        let end = i - 1 - k;
        let (mut i, mut k) = (mid as isize - 1, 0);
        while i > 0 && k < ENERGY_TOL {
            if remaining[at(i as usize, f)] < FRAME_THRESHOLD {
                k += 1;
            } else {
                k = 0;
            }
            clear(&mut remaining, i as usize, f);
            i -= 1;
        }
        let start = (i + 1 + k as isize).max(0) as usize;
        if end <= start || end - start <= MIN_NOTE_FRAMES {
            continue;
        }
        let amp = (start..end).map(|t| frames[at(t, f)]).sum::<f32>() / (end - start) as f32;
        notes.push((start, end, f as u8 + MIDI_OFFSET, amp));
    }
    notes.sort_by_key(|n| (n.0, n.2));
    notes
}

/// The notes in mono 22.05 kHz audio, in seconds.
pub fn transcribe(mono: &[f32], progress: &mut dyn FnMut(usize, usize), cancel: &AtomicBool) -> Result<Vec<Note>> {
    let p = posteriors(mono, progress, cancel)?;
    Ok(extract(&p)
        .into_iter()
        .map(|(s, e, pitch, amp)| Note { start: frame_time(s), end: frame_time(e), pitch, velocity: amp.clamp(0.0, 1.0) })
        .collect())
}

/// A bass line is one note at a time: of notes starting together the lowest
/// plays (higher ones are its overtones), and each note ends where the next
/// begins. Notes above `top` are not bass.
pub fn bass_line(mut notes: Vec<Note>, top: u8) -> Vec<Note> {
    notes.retain(|n| n.pitch <= top);
    notes.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.pitch.cmp(&b.pitch)));
    let mut out: Vec<Note> = Vec::new();
    for n in notes {
        if let Some(last) = out.last_mut() {
            if n.start - last.start < 0.06 {
                continue; // the same attack: the lower note is already in
            }
            if last.end > n.start {
                last.end = n.start;
            }
        }
        out.push(n);
    }
    out.retain(|n| n.end - n.start >= 0.06);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(midis: &[u8], seconds: f64) -> Vec<f32> {
        let len = (seconds * SAMPLE_RATE as f64) as usize;
        (0..len)
            .map(|i| {
                let t = i as f64 / SAMPLE_RATE as f64;
                let env = (t * 50.0).min(1.0) * ((seconds - t) * 50.0).clamp(0.0, 1.0);
                midis
                    .iter()
                    .map(|&m| {
                        let hz = 440.0 * 2f64.powf((m as f64 - 69.0) / 12.0);
                        // a few harmonics, like a real instrument
                        (1..=4).map(|h| (2.0 * std::f64::consts::PI * hz * h as f64 * t).sin() / h as f64).sum::<f64>()
                    })
                    .sum::<f64>() as f32
                    * env as f32
                    * 0.15
            })
            .collect()
    }

    /// The same notes Spotify's own basic_pitch gives for this audio
    /// (onnxruntime + note_creation.output_to_notes_polyphonic, checked with
    /// tools/notes-ai/parity.py): a C major chord at 0.5 s, plus the
    /// overtones the model hears in its buzzy tone.
    #[test]
    fn the_same_notes_as_basic_pitch() {
        let mut audio = vec![0.0f32; SAMPLE_RATE as usize / 2];
        audio.extend(tone(&[60, 64, 67], 2.0));
        audio.extend(vec![0.0f32; SAMPLE_RATE as usize * 3]);
        let p = posteriors(&audio, &mut |_, _| {}, &AtomicBool::new(false)).unwrap();
        let mut got: Vec<(usize, usize, u8, i32)> =
            extract(&p).into_iter().map(|(s, e, m, a)| (s, e, m, (a * 1e4).round() as i32)).collect();
        got.sort();
        assert_eq!(
            got,
            vec![
                (41, 218, 60, 7651),
                (43, 212, 91, 4541),
                (43, 218, 64, 7897),
                (43, 218, 67, 7034),
                (44, 212, 72, 3458),
                (45, 64, 88, 3029),
                (46, 177, 86, 3151),
                (134, 152, 88, 3113),
                (190, 209, 86, 3113),
            ]
        );
        assert!((frame_time(41) - 0.476).abs() < 0.01);
    }

    /// Writes the tone test's audio and posteriors for tools/notes-ai/parity.py.
    #[test]
    #[ignore]
    fn dump_for_parity() {
        let dir = std::path::PathBuf::from(std::env::var("R9_DUMP").expect("R9_DUMP"));
        let mut audio = vec![0.0f32; SAMPLE_RATE as usize / 2];
        audio.extend(tone(&[60, 64, 67], 2.0));
        audio.extend(vec![0.0f32; SAMPLE_RATE as usize * 3]);
        let p = posteriors(&audio, &mut |_, _| {}, &AtomicBool::new(false)).unwrap();
        let bytes = |v: &[f32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
        std::fs::write(dir.join("audio.f32"), bytes(&audio)).unwrap();
        std::fs::write(dir.join("frames.f32"), bytes(&p.frames)).unwrap();
        std::fs::write(dir.join("onsets.f32"), bytes(&p.onsets)).unwrap();
        let notes = extract(&p);
        std::fs::write(dir.join("notes.json"), serde_json::to_vec(&notes).unwrap()).unwrap();
    }

    /// R9_SONG=loop.wav cargo test --release -p samplevault-library --lib notes_ai::tests::real -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_audio_notes() {
        let path = std::path::PathBuf::from(std::env::var("R9_SONG").expect("R9_SONG"));
        let audio = crate::audio::decode_long(&path).unwrap();
        let mono = crate::audio::resample_hq(&audio.mono(), 1, audio.sample_rate, SAMPLE_RATE).unwrap();
        let t = std::time::Instant::now();
        let notes = transcribe(&mono, &mut |_, _| {}, &AtomicBool::new(false)).unwrap();
        let names = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
        let mut pcs = [0.0f64; 12];
        for n in &notes {
            pcs[n.pitch as usize % 12] += n.end - n.start;
        }
        eprintln!("{} notes in {:.1}s for {:.0}s of audio", notes.len(), t.elapsed().as_secs_f64(), mono.len() as f64 / SAMPLE_RATE as f64);
        eprintln!("time per pitch class: {:?}", names.iter().zip(pcs).map(|(n, v)| format!("{n} {v:.1}")).collect::<Vec<_>>());
        eprintln!("{:?}", &notes[..notes.len().min(24)].iter().map(|n| format!("{:.2}-{:.2} {}{}", n.start, n.end, names[n.pitch as usize % 12], n.pitch / 12 - 1)).collect::<Vec<_>>());
    }

    #[test]
    fn time_runs_on_across_windows() {
        assert_eq!(frame_time(0), 0.0);
        assert!((frame_time(142) - STRIDE as f64 / SAMPLE_RATE as f64).abs() < 1e-9);
        assert!(frame_time(143) > frame_time(142));
    }

    #[test]
    fn a_bass_line_plays_one_note_at_a_time() {
        let n = |s: f64, e: f64, p: u8| Note { start: s, end: e, pitch: p, velocity: 0.8 };
        let line = bass_line(vec![n(0.0, 1.2, 45), n(0.01, 1.0, 57), n(1.0, 2.0, 41), n(1.5, 1.8, 80)], 60);
        assert_eq!(line, vec![n(0.0, 1.0, 45), n(1.0, 2.0, 41)]);
    }
}
