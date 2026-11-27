//! Native multitrack stem player: every stem plays sample-locked through one
//! cpal output, with per-track gain, mute and solo (the app's main player
//! handles one file at a time).

use anyhow::{bail, ensure, Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use samplevault_library::audio::{decode_long, resample_hq};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    Arc, Mutex,
};

#[derive(Clone)]
struct Track {
    /// Stereo interleaved at the output device rate.
    samples: Arc<Vec<f32>>,
    gain: f32,
    mute: bool,
    solo: bool,
}

#[derive(Default)]
struct Shared {
    tracks: Mutex<Vec<Track>>,
    playing: AtomicBool,
    looping: AtomicBool,
    /// Position in output frames.
    cursor: AtomicU64,
    frames: AtomicU64,
    rate: AtomicU32,
    master: AtomicU32,
    open: AtomicBool,
    failed: AtomicBool,
}

#[derive(Clone, Default)]
pub struct StemPlayer {
    shared: Arc<Shared>,
}

#[derive(Serialize)]
pub struct Status {
    pub playing: bool,
    pub position: f64,
    pub duration: f64,
    pub tracks: usize,
    pub looping: bool,
}

fn open_output(shared: Arc<Shared>) -> Result<u32> {
    let (tx, rx) = std::sync::mpsc::sync_channel::<Result<u32>>(1);
    std::thread::Builder::new()
        .name("r9-stem-player".into())
        .spawn(move || {
            let opened = (|| -> Result<(cpal::Stream, u32)> {
                let device = cpal::default_host()
                    .default_output_device()
                    .context("Missing default audio output")?;
                let supported = device.default_output_config()?;
                let format = supported.sample_format();
                let config: cpal::StreamConfig = supported.into();
                ensure!(config.channels > 0, "Invalid audio output configuration");
                let rate = config.sample_rate.0;
                let stream = match format {
                    cpal::SampleFormat::F32 => build::<f32>(&device, &config, shared.clone())?,
                    cpal::SampleFormat::I16 => build::<i16>(&device, &config, shared.clone())?,
                    cpal::SampleFormat::U16 => build::<u16>(&device, &config, shared.clone())?,
                    _ => bail!("Unsupported audio output sample format"),
                };
                stream.play()?;
                Ok((stream, rate))
            })();
            match opened {
                Ok((_stream, rate)) => {
                    let _ = tx.send(Ok(rate));
                    while !shared.failed.load(Ordering::Acquire) {
                        std::thread::sleep(std::time::Duration::from_millis(200));
                    }
                    shared.open.store(false, Ordering::Release);
                }
                Err(e) => {
                    let _ = tx.send(Err(e));
                }
            }
        })?;
    rx.recv().context("Audio output did not start")?
}

fn build<T: cpal::SizedSample + cpal::FromSample<f32>>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    shared: Arc<Shared>,
) -> Result<cpal::Stream> {
    let channels = config.channels as usize;
    let errors = shared.clone();
    let stream = device.build_output_stream(
        config,
        move |output: &mut [T], _| {
            let silence = T::from_sample(0.0);
            let Ok(tracks) = shared.tracks.try_lock() else {
                output.fill(silence);
                return;
            };
            if !shared.playing.load(Ordering::Acquire) || tracks.is_empty() {
                output.fill(silence);
                return;
            }
            let frames = shared.frames.load(Ordering::Relaxed);
            let looping = shared.looping.load(Ordering::Relaxed);
            let master = f32::from_bits(shared.master.load(Ordering::Relaxed));
            let any_solo = tracks.iter().any(|t| t.solo);
            let mut cursor = shared.cursor.load(Ordering::Relaxed);
            for frame in output.chunks_mut(channels) {
                if cursor >= frames {
                    if looping && frames > 0 {
                        cursor = 0;
                    } else {
                        shared.playing.store(false, Ordering::Release);
                        cursor = 0;
                        frame.fill(silence);
                        continue;
                    }
                }
                let i = cursor as usize * 2;
                let (mut l, mut r) = (0.0f32, 0.0f32);
                for t in tracks.iter() {
                    let audible = if any_solo { t.solo } else { !t.mute };
                    if audible {
                        if let Some(s) = t.samples.get(i..i + 2) {
                            l += s[0] * t.gain;
                            r += s[1] * t.gain;
                        }
                    }
                }
                l *= master;
                r *= master;
                match channels {
                    1 => frame[0] = T::from_sample(((l + r) * 0.5).clamp(-1.0, 1.0)),
                    _ => {
                        frame[0] = T::from_sample(l.clamp(-1.0, 1.0));
                        frame[1] = T::from_sample(r.clamp(-1.0, 1.0));
                        for extra in frame.iter_mut().skip(2) {
                            *extra = silence;
                        }
                    }
                }
                cursor += 1;
            }
            shared.cursor.store(cursor, Ordering::Relaxed);
        },
        move |_| errors.failed.store(true, Ordering::Release),
        None,
    )?;
    Ok(stream)
}

impl StemPlayer {
    fn ensure_output(&self) -> Result<u32> {
        if self.shared.open.load(Ordering::Acquire) && !self.shared.failed.load(Ordering::Acquire)
        {
            return Ok(self.shared.rate.load(Ordering::Relaxed));
        }
        self.shared.failed.store(false, Ordering::Release);
        let rate = open_output(self.shared.clone())?;
        self.shared.rate.store(rate, Ordering::Relaxed);
        self.shared.master.store(1.0f32.to_bits(), Ordering::Relaxed);
        self.shared.open.store(true, Ordering::Release);
        Ok(rate)
    }

    /// Decode every stem, resample to the device rate and load them together.
    pub fn load(&self, paths: Vec<PathBuf>) -> Result<Status> {
        ensure!(!paths.is_empty() && paths.len() <= 8, "Choose 1–8 stems to play");
        let rate = self.ensure_output()?;
        let mut tracks = Vec::with_capacity(paths.len());
        let mut frames = 0usize;
        for path in &paths {
            let audio = decode_long(path)?;
            let ch = audio.channels as usize;
            let mut stereo: Vec<f32> = audio
                .samples
                .chunks_exact(ch)
                .flat_map(|f| [f[0], if ch > 1 { f[1] } else { f[0] }])
                .collect();
            if audio.sample_rate != rate {
                stereo = resample_hq(&stereo, 2, audio.sample_rate, rate)?;
            }
            frames = frames.max(stereo.len() / 2);
            tracks.push(Track {
                samples: Arc::new(stereo),
                gain: 1.0,
                mute: false,
                solo: false,
            });
        }
        self.shared.playing.store(false, Ordering::Release);
        *self.shared.tracks.lock().unwrap_or_else(|e| e.into_inner()) = tracks;
        self.shared.frames.store(frames as u64, Ordering::Relaxed);
        self.shared.cursor.store(0, Ordering::Relaxed);
        Ok(self.status())
    }

    pub fn control(&self, action: &str, value: Option<f64>) -> Result<()> {
        let rate = self.shared.rate.load(Ordering::Relaxed).max(1) as f64;
        match action {
            "play" => self.shared.playing.store(true, Ordering::Release),
            "pause" => self.shared.playing.store(false, Ordering::Release),
            "toggle" => {
                self.shared.playing.fetch_xor(true, Ordering::AcqRel);
            }
            "stop" => {
                self.shared.playing.store(false, Ordering::Release);
                self.shared.cursor.store(0, Ordering::Relaxed);
            }
            "seek" => {
                let seconds = value.unwrap_or(0.0);
                ensure!(seconds.is_finite(), "Invalid playback position");
                let frames = self.shared.frames.load(Ordering::Relaxed);
                let at = ((seconds.max(0.0) * rate) as u64).min(frames.saturating_sub(1));
                self.shared.cursor.store(at, Ordering::Relaxed);
            }
            "loop" => self
                .shared
                .looping
                .store(value.unwrap_or(0.0) != 0.0, Ordering::Relaxed),
            "volume" => {
                let v = value.unwrap_or(1.0);
                ensure!(v.is_finite(), "Invalid volume");
                self.shared
                    .master
                    .store((v.clamp(0.0, 1.5) as f32).to_bits(), Ordering::Relaxed);
            }
            "unload" => {
                self.shared.playing.store(false, Ordering::Release);
                self.shared.tracks.lock().unwrap_or_else(|e| e.into_inner()).clear();
                self.shared.frames.store(0, Ordering::Relaxed);
            }
            _ => bail!("Unknown stem player command"),
        }
        Ok(())
    }

    pub fn set_track(&self, index: usize, gain: f32, mute: bool, solo: bool) -> Result<()> {
        ensure!(gain.is_finite(), "Invalid gain");
        let mut tracks = self.shared.tracks.lock().unwrap_or_else(|e| e.into_inner());
        let track = tracks.get_mut(index).context("No such stem")?;
        track.gain = gain.clamp(0.0, 2.0);
        track.mute = mute;
        track.solo = solo;
        Ok(())
    }

    pub fn status(&self) -> Status {
        let rate = self.shared.rate.load(Ordering::Relaxed).max(1) as f64;
        Status {
            playing: self.shared.playing.load(Ordering::Acquire),
            position: self.shared.cursor.load(Ordering::Relaxed) as f64 / rate,
            duration: self.shared.frames.load(Ordering::Relaxed) as f64 / rate,
            tracks: self.shared.tracks.lock().map(|t| t.len()).unwrap_or(0),
            looping: self.shared.looping.load(Ordering::Relaxed),
        }
    }
}
