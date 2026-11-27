//! Progressive decoding: start playing a preview while it is still downloading.
//!
//! A downloader appends bytes to [`Growing`]; a decoder thread reads them through a
//! blocking reader and reports decoded audio in chunks: once early (enough to start
//! playback) and then periodically, plus a final complete buffer.
use crate::audio::Audio;
use anyhow::{Context, Result};
use std::{
    io::{Read, Seek, SeekFrom},
    sync::{Arc, Condvar, Mutex},
    time::Duration,
};
use symphonia::core::{
    audio::SampleBuffer,
    codecs::DecoderOptions,
    errors::Error as SymphoniaError,
    formats::FormatOptions,
    io::{MediaSource, MediaSourceStream},
    meta::MetadataOptions,
    probe::Hint,
};

#[derive(Default)]
struct State {
    data: Vec<u8>,
    done: bool,
    failed: Option<String>,
}

/// A byte buffer that fills while it is being read.
#[derive(Default)]
pub struct Growing {
    state: Mutex<State>,
    ready: Condvar,
}

impl Growing {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }
    pub fn push(&self, bytes: &[u8]) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.data.extend_from_slice(bytes);
        self.ready.notify_all();
    }
    pub fn finish(&self) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.done = true;
        self.ready.notify_all();
    }
    pub fn fail(&self, reason: impl Into<String>) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.failed = Some(reason.into());
        s.done = true;
        self.ready.notify_all();
    }
    /// Copy of everything received so far (used to store the finished file).
    pub fn snapshot(&self) -> Vec<u8> {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).data.clone()
    }
    pub fn reader(self: &Arc<Self>, timeout: Duration) -> GrowingReader {
        GrowingReader { source: self.clone(), position: 0, timeout }
    }
}

/// Blocking reader over [`Growing`]: waits for more bytes until the download ends.
pub struct GrowingReader {
    source: Arc<Growing>,
    position: usize,
    timeout: Duration,
}

impl Read for GrowingReader {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let mut s = self.source.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(reason) = &s.failed {
                return Err(std::io::Error::other(reason.clone()));
            }
            if self.position < s.data.len() {
                let n = out.len().min(s.data.len() - self.position);
                out[..n].copy_from_slice(&s.data[self.position..self.position + n]);
                self.position += n;
                return Ok(n);
            }
            if s.done {
                return Ok(0);
            }
            let (next, waited) = self
                .source
                .ready
                .wait_timeout(s, self.timeout)
                .unwrap_or_else(|e| e.into_inner());
            s = next;
            if waited.timed_out() && self.position >= s.data.len() && !s.done {
                return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "Preview download stalled"));
            }
        }
    }
}

impl Seek for GrowingReader {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        // Only cheap forward/backward moves inside what has arrived are supported;
        // the source is declared non-seekable so the demuxer never relies on this.
        let len = self.source.state.lock().unwrap_or_else(|e| e.into_inner()).data.len() as i64;
        let target = match to {
            SeekFrom::Start(n) => n as i64,
            SeekFrom::Current(d) => self.position as i64 + d,
            SeekFrom::End(d) => len + d,
        };
        if target < 0 || target > len {
            return Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "Seek beyond downloaded data"));
        }
        self.position = target as usize;
        Ok(self.position as u64)
    }
}

impl MediaSource for GrowingReader {
    fn is_seekable(&self) -> bool {
        false
    }
    fn byte_len(&self) -> Option<u64> {
        None
    }
}

/// Progress events while decoding a growing stream.
pub enum Progress {
    /// First playable audio (at least `start_seconds`).
    Ready(Audio),
    /// More audio decoded (the whole buffer so far).
    More(Audio),
    /// Everything decoded.
    Complete(Audio),
}

/// Decode `reader` incrementally, calling `on` with [`Progress`] events.
/// Returns the complete audio. `start_seconds` controls how much is decoded
/// before playback may start; the first update follows after `step_seconds`, each
/// later one after twice the previous interval.
pub fn decode_progressive(
    reader: GrowingReader,
    extension: &str,
    start_seconds: f32,
    step_seconds: f32,
    mut on: impl FnMut(Progress),
) -> Result<Audio> {
    let stream = MediaSourceStream::new(Box::new(reader), Default::default());
    let mut hint = Hint::new();
    if !extension.is_empty() {
        hint.with_extension(extension);
    }
    let mut format = symphonia::default::get_probe()
        .format(&hint, stream, &FormatOptions::default(), &MetadataOptions::default())
        .context("Unsupported preview format")?
        .format;
    let track = format.default_track().context("Preview has no audio track")?.clone();
    let rate = track.codec_params.sample_rate.context("Unknown sample rate")?;
    let channels = track.codec_params.channels.map(|c| c.count()).context("Unknown channels")? as u16;
    let mut decoder = symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default())?;
    let per_second = rate as usize * channels as usize;
    let start_at = (per_second as f32 * start_seconds) as usize;
    let mut step = (per_second as f32 * step_seconds).max(1.0) as usize;
    let mut samples: Vec<f32> = Vec::new();
    let mut started = false;
    let mut reported = 0usize;
    let snapshot = |samples: &Vec<f32>| Audio { samples: samples.clone(), sample_rate: rate, channels };
    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(SymphoniaError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SymphoniaError::IoError(e)) => return Err(anyhow::anyhow!(e)),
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
        let mut buf = SampleBuffer::<f32>::new(audio.frames() as u64, *audio.spec());
        buf.copy_interleaved_ref(audio);
        samples.extend_from_slice(buf.samples());
        if !started && samples.len() >= start_at {
            started = true;
            reported = samples.len();
            on(Progress::Ready(snapshot(&samples)));
        } else if started && samples.len() >= reported + step {
            reported = samples.len();
            // Geometric steps keep the total copying linear in the file length.
            step = step.saturating_mul(2);
            on(Progress::More(snapshot(&samples)));
        }
    }
    anyhow::ensure!(!samples.is_empty(), "Preview contained no audio");
    let complete = Audio { samples, sample_rate: rate, channels };
    if !started {
        on(Progress::Ready(complete.clone()));
    }
    on(Progress::Complete(complete.clone()));
    Ok(complete)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn wav(seconds: f32) -> Vec<u8> {
        let rate = 44_100u32;
        let frames = (rate as f32 * seconds) as usize;
        let mut out = Vec::new();
        let data_len = (frames * 4) as u32;
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_len).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(rate * 4).to_le_bytes());
        out.extend_from_slice(&4u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        for i in 0..frames {
            let v = ((i as f32 * 0.05).sin() * 12_000.0) as i16;
            out.extend_from_slice(&v.to_le_bytes());
            out.extend_from_slice(&v.to_le_bytes());
        }
        out
    }

    #[test]
    fn playback_can_start_before_the_download_finishes() {
        let bytes = wav(6.0);
        let growing = Growing::new();
        let feeder = {
            let g = growing.clone();
            std::thread::spawn(move || {
                for chunk in bytes.chunks(64 * 1024) {
                    g.push(chunk);
                    std::thread::sleep(Duration::from_millis(40)); // ~1.6 MB/s link
                }
                g.finish();
            })
        };
        let started = Instant::now();
        let mut ready_after = None;
        let mut updates = 0;
        let audio = decode_progressive(growing.reader(Duration::from_secs(5)), "wav", 0.4, 1.0, |p| match p {
            Progress::Ready(a) => {
                ready_after = Some(started.elapsed());
                assert!(a.duration() >= 0.4);
            }
            Progress::More(_) => updates += 1,
            Progress::Complete(_) => {}
        })
        .unwrap();
        feeder.join().unwrap();
        let total = started.elapsed();
        let ready = ready_after.unwrap();
        assert!((audio.duration() - 6.0).abs() < 0.01);
        assert!(updates >= 2, "playback buffer grows while downloading");
        assert!(ready * 4 < total, "first audio ({ready:?}) long before the download ends ({total:?})");
    }

    #[test]
    fn a_stalled_download_fails_instead_of_hanging() {
        let growing = Growing::new();
        growing.push(&wav(1.0)[..100]);
        let result = decode_progressive(growing.reader(Duration::from_millis(100)), "wav", 0.4, 1.0, |_| {});
        assert!(result.is_err());
    }
}
