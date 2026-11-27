//! Stem separation pipeline (HTDemucs-style), independent of the inference
//! backend. The neural network sits behind [`StemModel`]; everything around it
//! — resampling, normalisation, chunking, overlap-add, residual handling and
//! the HQ second pass — lives here so it can be tested with a fake model.
//!
//! Defaults follow the reference implementation (Demucs `apply_model` with
//! `split=True`): 44.1 kHz, 7.8 s segments, 25 % overlap, linear transition
//! weights.

use crate::audio::{resample_hq, Audio};
use anyhow::{bail, ensure, Result};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};

pub const SAMPLE_RATE: u32 = 44_100;
pub const SEGMENT_SECONDS: f32 = 7.8;
/// Demucs reference default (FL Studio uses 0.1); higher overlap = smoother seams.
pub const DEFAULT_OVERLAP: f32 = 0.25;
pub const DEFAULT_TRANSITION_POWER: f32 = 1.0;
/// Model output order (HTDemucs `sources`).
pub const SOURCES: usize = 4;

/// Frames per model segment: `int(7.8 * 44100)`.
pub fn segment_frames() -> usize {
    (SEGMENT_SECONDS * SAMPLE_RATE as f32) as usize
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stem {
    Drums = 0,
    Bass = 1,
    /// The model calls this source `other`; the UI shows it as instruments.
    Instruments = 2,
    Vocals = 3,
}

impl Stem {
    pub const ALL: [Stem; SOURCES] = [Stem::Drums, Stem::Bass, Stem::Instruments, Stem::Vocals];
    pub fn index(self) -> usize {
        self as usize
    }
    pub fn name(self) -> &'static str {
        match self {
            Stem::Drums => "drums",
            Stem::Bass => "bass",
            Stem::Instruments => "instruments",
            Stem::Vocals => "vocals",
        }
    }
}

/// What to do with the energy the selected stems do not cover.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "stem", rename_all = "snake_case")]
pub enum Mode {
    /// Write only the selected stems.
    SelectedOnly,
    /// Vocals plus everything else (`mix - vocals`).
    VocalDenoise,
    /// Raw model output for the selected stems.
    Standard,
    /// Add the residual (`mix - Σ stems`) into one stem.
    ResidualInto(Stem),
    /// Write the residual as an extra stream.
    ExtraResidual,
    /// Write the selected stems plus one stream holding everything else.
    CombineUnselected,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Options {
    pub stems: Vec<Stem>,
    pub mode: Mode,
    /// Second pass over the residual to recover drums the first pass missed.
    pub hq: bool,
    #[serde(default = "default_overlap")]
    pub overlap: f32,
    #[serde(default = "default_power")]
    pub transition_power: f32,
}
fn default_overlap() -> f32 {
    DEFAULT_OVERLAP
}
fn default_power() -> f32 {
    DEFAULT_TRANSITION_POWER
}

impl Default for Options {
    fn default() -> Self {
        Self {
            stems: Stem::ALL.to_vec(),
            mode: Mode::ExtraResidual,
            hq: false,
            overlap: DEFAULT_OVERLAP,
            transition_power: DEFAULT_TRANSITION_POWER,
        }
    }
}

impl Options {
    fn selected(&self, stem: Stem) -> bool {
        self.stems.contains(&stem)
    }
    fn validate(&self) -> Result<()> {
        ensure!(
            (0.0..0.95).contains(&self.overlap),
            "Overlap must be between 0 and 0.95"
        );
        ensure!(
            self.transition_power >= 1.0,
            "Transition power must be at least 1"
        );
        if !matches!(self.mode, Mode::VocalDenoise) {
            ensure!(!self.stems.is_empty(), "Choose at least one stem");
        }
        Ok(())
    }
}

/// A source-separation network operating on one fixed-length segment.
pub trait StemModel {
    /// Segment length in frames at [`SAMPLE_RATE`].
    fn segment_frames(&self) -> usize {
        segment_frames()
    }
    /// `input` is planar stereo `[2][frames]`; `output` is `[SOURCES][2][frames]`.
    fn forward(&mut self, input: &[f32], frames: usize, output: &mut [f32]) -> Result<()>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Separate,
    Refine,
}

/// Progress callback: `(stage, finished segments, total segments)`.
pub type Progress<'a> = dyn FnMut(Stage, usize, usize) + 'a;

#[derive(Clone, Debug)]
pub struct StemAudio {
    /// File-friendly label: drums, bass, instruments, vocals or residual.
    pub name: String,
    pub stem: Option<Stem>,
    pub audio: Audio,
}

/// Planar stereo buffer at the model rate.
#[derive(Clone, Debug, PartialEq)]
struct Planar {
    l: Vec<f32>,
    r: Vec<f32>,
}
impl Planar {
    fn zeros(n: usize) -> Self {
        Self {
            l: vec![0.0; n],
            r: vec![0.0; n],
        }
    }
    fn len(&self) -> usize {
        self.l.len()
    }
    fn add(&mut self, other: &Planar) {
        for (a, b) in self.l.iter_mut().zip(&other.l) {
            *a += b;
        }
        for (a, b) in self.r.iter_mut().zip(&other.r) {
            *a += b;
        }
    }
    fn sub(&mut self, other: &Planar) {
        for (a, b) in self.l.iter_mut().zip(&other.l) {
            *a -= b;
        }
        for (a, b) in self.r.iter_mut().zip(&other.r) {
            *a -= b;
        }
    }
}

/// Convert any decoded audio into planar 44.1 kHz stereo.
fn to_model_input(audio: &Audio) -> Result<Planar> {
    ensure!(audio.channels >= 1 && audio.frames() > 0, "Audio file is empty");
    let ch = audio.channels as usize;
    let mut stereo = Vec::with_capacity(audio.frames() * 2);
    for frame in audio.samples.chunks_exact(ch) {
        let (l, r) = if ch == 1 {
            (frame[0], frame[0])
        } else {
            (frame[0], frame[1])
        };
        stereo.push(l);
        stereo.push(r);
    }
    if audio.sample_rate != SAMPLE_RATE {
        stereo = resample_hq(&stereo, 2, audio.sample_rate, SAMPLE_RATE)?;
    }
    let n = stereo.len() / 2;
    let mut out = Planar::zeros(n);
    for (i, f) in stereo.chunks_exact(2).enumerate() {
        out.l[i] = f[0];
        out.r[i] = f[1];
    }
    Ok(out)
}

fn from_model_output(planar: &Planar, rate: u32, frames: usize) -> Result<Audio> {
    let mut stereo = Vec::with_capacity(planar.len() * 2);
    for i in 0..planar.len() {
        stereo.push(planar.l[i]);
        stereo.push(planar.r[i]);
    }
    if rate != SAMPLE_RATE {
        stereo = resample_hq(&stereo, 2, SAMPLE_RATE, rate)?;
    }
    stereo.resize(frames * 2, 0.0);
    Ok(Audio {
        samples: stereo,
        sample_rate: rate,
        channels: 2,
    })
}

/// Mean and (unbiased) standard deviation of the mono reference, as in Demucs.
fn reference_stats(mix: &Planar) -> (f32, f32) {
    let n = mix.len().max(1);
    let mono = |i: usize| (mix.l[i] + mix.r[i]) * 0.5;
    let mean = (0..mix.len()).map(|i| mono(i) as f64).sum::<f64>() / n as f64;
    let var = (0..mix.len())
        .map(|i| (mono(i) as f64 - mean).powi(2))
        .sum::<f64>()
        / (n.saturating_sub(1).max(1)) as f64;
    (mean as f32, (var.sqrt() as f32).max(1e-8))
}

/// Linear (triangular) transition weights raised to `power`, as in Demucs.
fn transition_weights(segment: usize, power: f32) -> Vec<f32> {
    let half = segment / 2;
    let mut w: Vec<f32> = (1..=half).map(|v| v as f32).collect();
    w.extend((1..=segment - half).rev().map(|v| v as f32));
    let max = w.iter().copied().fold(0.0_f32, f32::max).max(1.0);
    w.iter().map(|v| (v / max).powf(power)).collect()
}

/// Run the model over the whole (already normalised) mix with overlap-add.
fn apply_model(
    model: &mut dyn StemModel,
    mix: &Planar,
    overlap: f32,
    power: f32,
    stage: Stage,
    progress: &mut Progress<'_>,
    cancel: &AtomicBool,
) -> Result<Vec<Planar>> {
    let n = mix.len();
    let segment = model.segment_frames();
    ensure!(segment > 0, "Model segment length is zero");
    let stride = (((1.0 - overlap) * segment as f32) as usize).max(1);
    let weight = transition_weights(segment, power);
    let offsets: Vec<usize> = (0..n).step_by(stride).collect();
    let mut out = vec![Planar::zeros(n); SOURCES];
    let mut sum_weight = vec![0.0_f32; n];
    let mut input = vec![0.0_f32; 2 * segment];
    let mut output = vec![0.0_f32; SOURCES * 2 * segment];
    progress(stage, 0, offsets.len());
    for (k, &offset) in offsets.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            bail!("Separation cancelled");
        }
        let length = segment.min(n - offset);
        // A short tail chunk is centred in the segment with real audio before it
        // (TensorChunk.padded), then centre-trimmed back to its length.
        let pad = (segment - length) / 2;
        let start = offset as isize - pad as isize;
        for i in 0..segment {
            let src = start + i as isize;
            let (l, r) = if src >= 0 && (src as usize) < n {
                (mix.l[src as usize], mix.r[src as usize])
            } else {
                (0.0, 0.0)
            };
            input[i] = l;
            input[segment + i] = r;
        }
        output.fill(0.0);
        model.forward(&input, segment, &mut output)?;
        for s in 0..SOURCES {
            let base = s * 2 * segment;
            for i in 0..length {
                let w = weight[i];
                out[s].l[offset + i] += w * output[base + pad + i];
                out[s].r[offset + i] += w * output[base + segment + pad + i];
            }
        }
        for i in 0..length {
            sum_weight[offset + i] += weight[i];
        }
        progress(stage, k + 1, offsets.len());
    }
    for p in &mut out {
        for i in 0..n {
            let w = sum_weight[i].max(f32::MIN_POSITIVE);
            p.l[i] /= w;
            p.r[i] /= w;
        }
    }
    Ok(out)
}

/// Normalise, separate, de-normalise.
fn separate_planar(
    model: &mut dyn StemModel,
    mix: &Planar,
    opts: &Options,
    stage: Stage,
    progress: &mut Progress<'_>,
    cancel: &AtomicBool,
) -> Result<Vec<Planar>> {
    let (mean, std) = reference_stats(mix);
    let mut norm = mix.clone();
    for v in norm.l.iter_mut().chain(norm.r.iter_mut()) {
        *v = (*v - mean) / std;
    }
    let mut sources = apply_model(
        model,
        &norm,
        opts.overlap,
        opts.transition_power,
        stage,
        progress,
        cancel,
    )?;
    for p in &mut sources {
        for v in p.l.iter_mut().chain(p.r.iter_mut()) {
            *v = *v * std + mean;
        }
    }
    Ok(sources)
}

/// Total model segments the job will run, for progress estimates.
pub fn planned_segments(audio: &Audio, opts: &Options) -> usize {
    let frames = (audio.frames() as f64 * SAMPLE_RATE as f64 / audio.sample_rate as f64) as usize;
    let stride = (((1.0 - opts.overlap) * segment_frames() as f32) as usize).max(1);
    let once = frames.div_ceil(stride);
    if hq_applies(opts) {
        once * 2
    } else {
        once
    }
}

fn hq_applies(opts: &Options) -> bool {
    opts.hq && !matches!(opts.mode, Mode::VocalDenoise) && opts.selected(Stem::Drums)
}

/// Separate `audio` into stems. Output audio keeps the input sample rate and
/// length and is always stereo.
pub fn separate(
    model: &mut dyn StemModel,
    audio: &Audio,
    opts: &Options,
    progress: &mut Progress<'_>,
    cancel: &AtomicBool,
) -> Result<Vec<StemAudio>> {
    opts.validate()?;
    let mix = to_model_input(audio)?;
    let mut sources = separate_planar(model, &mix, opts, Stage::Separate, progress, cancel)?;

    let residual_of = |sources: &[Planar]| {
        let mut r = mix.clone();
        for s in sources {
            r.sub(s);
        }
        r
    };

    if hq_applies(opts) {
        let residual = residual_of(&sources);
        let again = separate_planar(model, &residual, opts, Stage::Refine, progress, cancel)?;
        sources[Stem::Drums.index()].add(&again[Stem::Drums.index()]);
    }

    let residual = residual_of(&sources);
    let mut streams: Vec<(String, Option<Stem>, Planar)> = Vec::new();
    let selected: Vec<Stem> = Stem::ALL.into_iter().filter(|s| opts.selected(*s)).collect();
    let push_selected = |streams: &mut Vec<(String, Option<Stem>, Planar)>, sources: &[Planar]| {
        for s in &selected {
            streams.push((s.name().into(), Some(*s), sources[s.index()].clone()));
        }
    };
    match opts.mode {
        Mode::SelectedOnly | Mode::Standard => push_selected(&mut streams, &sources),
        Mode::VocalDenoise => {
            let vocals = sources[Stem::Vocals.index()].clone();
            let mut rest = mix.clone();
            rest.sub(&vocals);
            streams.push(("vocals".into(), Some(Stem::Vocals), vocals));
            streams.push(("residual".into(), None, rest));
        }
        Mode::ResidualInto(target) => {
            sources[target.index()].add(&residual);
            push_selected(&mut streams, &sources);
            if !opts.selected(target) {
                streams.push((target.name().into(), Some(target), sources[target.index()].clone()));
            }
        }
        Mode::ExtraResidual => {
            push_selected(&mut streams, &sources);
            streams.push(("residual".into(), None, residual));
        }
        Mode::CombineUnselected => {
            push_selected(&mut streams, &sources);
            let mut rest = mix.clone();
            for s in &selected {
                rest.sub(&sources[s.index()]);
            }
            streams.push(("residual".into(), None, rest));
        }
    }

    let frames = audio.frames();
    streams
        .into_iter()
        .map(|(name, stem, planar)| {
            Ok(StemAudio {
                name,
                stem,
                audio: from_model_output(&planar, audio.sample_rate, frames)?,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Splits the input into fixed fractions per source so the sources sum to
    /// the input exactly; segment length is configurable to keep tests fast.
    struct FakeModel {
        segment: usize,
        gains: [f32; SOURCES],
        calls: usize,
    }
    impl StemModel for FakeModel {
        fn segment_frames(&self) -> usize {
            self.segment
        }
        fn forward(&mut self, input: &[f32], frames: usize, output: &mut [f32]) -> Result<()> {
            assert_eq!(input.len(), 2 * frames);
            self.calls += 1;
            for s in 0..SOURCES {
                for i in 0..2 * frames {
                    output[s * 2 * frames + i] = input[i] * self.gains[s];
                }
            }
            Ok(())
        }
    }
    fn fake(gains: [f32; SOURCES]) -> FakeModel {
        FakeModel {
            segment: 1000,
            gains,
            calls: 0,
        }
    }

    fn tone(frames: usize, rate: u32, channels: u16) -> Audio {
        let mut samples = Vec::new();
        for i in 0..frames {
            let t = i as f32 / rate as f32;
            for c in 0..channels {
                samples.push(0.4 * (t * 440.0 * std::f32::consts::TAU + c as f32).sin());
            }
        }
        // Zero mono mean so Demucs' per-source `+ mean` does not blur the maths.
        let mean = samples.iter().sum::<f32>() / samples.len() as f32;
        for v in &mut samples {
            *v -= mean;
        }
        Audio {
            samples,
            sample_rate: rate,
            channels,
        }
    }

    fn run(model: &mut FakeModel, audio: &Audio, opts: &Options) -> Vec<StemAudio> {
        let cancel = AtomicBool::new(false);
        separate(model, audio, opts, &mut |_, _, _| {}, &cancel).unwrap()
    }

    fn max_diff(a: &[f32], b: &[f32]) -> f32 {
        assert_eq!(a.len(), b.len());
        a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)
    }

    #[test]
    fn weights_match_demucs_shape() {
        let w = transition_weights(6, 1.0);
        assert_eq!(w, vec![1.0 / 3.0, 2.0 / 3.0, 1.0, 1.0, 2.0 / 3.0, 1.0 / 3.0]);
        assert_eq!(segment_frames(), 343_980);
    }

    #[test]
    fn overlap_add_reconstructs_identity_model() {
        let audio = tone(4321, SAMPLE_RATE, 2);
        let mut model = fake([1.0, 0.0, 0.0, 0.0]);
        let opts = Options {
            mode: Mode::Standard,
            ..Options::default()
        };
        let out = run(&mut model, &audio, &opts);
        assert_eq!(out.len(), 4);
        assert_eq!(out[0].name, "drums");
        assert!(max_diff(&out[0].audio.samples, &audio.samples) < 1e-4);
        assert!(out[1].audio.samples.iter().all(|v| v.abs() < 1e-4));
        // ceil(4321 / 750) segments at 25 % overlap
        assert_eq!(model.calls, 6);
    }

    #[test]
    fn residual_is_mix_minus_sources() {
        let audio = tone(2500, SAMPLE_RATE, 2);
        let mut model = fake([0.25, 0.25, 0.25, 0.0]);
        let out = run(&mut model, &audio, &Options::default());
        let names: Vec<_> = out.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["drums", "bass", "instruments", "vocals", "residual"]);
        let mut sum = vec![0.0; audio.samples.len()];
        for s in &out {
            for (a, b) in sum.iter_mut().zip(&s.audio.samples) {
                *a += b;
            }
        }
        assert!(max_diff(&sum, &audio.samples) < 1e-4);
    }

    #[test]
    fn modes_produce_expected_streams() {
        let audio = tone(1500, SAMPLE_RATE, 2);
        let names = |mode, stems: Vec<Stem>| {
            let opts = Options {
                stems,
                mode,
                ..Options::default()
            };
            run(&mut fake([0.25; 4]), &audio, &opts)
                .into_iter()
                .map(|s| s.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(names(Mode::VocalDenoise, vec![]), ["vocals", "residual"]);
        assert_eq!(
            names(Mode::SelectedOnly, vec![Stem::Vocals, Stem::Bass]),
            ["bass", "vocals"]
        );
        assert_eq!(
            names(Mode::CombineUnselected, vec![Stem::Vocals]),
            ["vocals", "residual"]
        );
        assert_eq!(
            names(Mode::ResidualInto(Stem::Instruments), Stem::ALL.to_vec()).len(),
            4
        );
    }

    #[test]
    fn combine_unselected_keeps_everything_else() {
        let audio = tone(1500, SAMPLE_RATE, 2);
        let opts = Options {
            stems: vec![Stem::Vocals],
            mode: Mode::CombineUnselected,
            ..Options::default()
        };
        let out = run(&mut fake([0.1, 0.2, 0.3, 0.4]), &audio, &opts);
        let sum: Vec<f32> = out[0]
            .audio
            .samples
            .iter()
            .zip(&out[1].audio.samples)
            .map(|(a, b)| a + b)
            .collect();
        assert!(max_diff(&sum, &audio.samples) < 1e-4);
    }

    #[test]
    fn hq_runs_a_second_pass_into_drums() {
        let audio = tone(1500, SAMPLE_RATE, 2);
        let opts = Options {
            hq: true,
            mode: Mode::Standard,
            ..Options::default()
        };
        let mut model = fake([0.5, 0.0, 0.0, 0.0]);
        let out = run(&mut model, &audio, &opts);
        // pass 1: drums = 0.5 mix, residual = 0.5 mix; pass 2 adds 0.25 mix.
        assert_eq!(model.calls, 4);
        let expect: Vec<f32> = audio.samples.iter().map(|v| v * 0.75).collect();
        assert!(max_diff(&out[0].audio.samples, &expect) < 1e-4);
        assert_eq!(planned_segments(&audio, &opts), 2); // 1 real segment x 2 passes
    }

    #[test]
    fn mono_and_other_rates_round_trip() {
        let audio = tone(4800, 48_000, 1);
        let opts = Options {
            stems: vec![Stem::Drums],
            mode: Mode::SelectedOnly,
            ..Options::default()
        };
        let out = run(&mut fake([1.0, 0.0, 0.0, 0.0]), &audio, &opts);
        let a = &out[0].audio;
        assert_eq!((a.sample_rate, a.channels, a.frames()), (48_000, 2, 4800));
        let left: Vec<f32> = a.samples.iter().step_by(2).copied().collect();
        // Resampling twice loses a little at the edges; compare the middle.
        assert!(max_diff(&left[200..4600], &audio.samples[200..4600]) < 2e-2);
    }

    #[test]
    fn cancel_stops_between_segments() {
        let audio = tone(5000, SAMPLE_RATE, 2);
        let cancel = AtomicBool::new(true);
        let err = separate(
            &mut fake([1.0; 4]),
            &audio,
            &Options::default(),
            &mut |_, _, _| {},
            &cancel,
        )
        .unwrap_err();
        assert!(err.to_string().contains("cancelled"));
    }

    #[test]
    fn rejects_empty_selection() {
        let audio = tone(100, SAMPLE_RATE, 2);
        let cancel = AtomicBool::new(false);
        let opts = Options {
            stems: vec![],
            ..Options::default()
        };
        assert!(separate(&mut fake([1.0; 4]), &audio, &opts, &mut |_, _, _| {}, &cancel).is_err());
    }
}
