//! Streaming output. Network and packet decoding run solely on the producer thread.
use crate::{playback::recover_output, playback_issue::PlaybackIssue, State};
use anyhow::{ensure, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use r9_cloud_library::stream_decode::PacketDecoder;
use std::sync::{
    atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::*},
    Arc, Mutex, OnceLock,
};
fn producer_runtime() -> tokio::runtime::Handle {
    tokio::runtime::Handle::try_current()
        .unwrap_or_else(|_| tauri::async_runtime::handle().inner().clone())
}
struct Ring {
    data: Vec<AtomicU32>,
    read: AtomicUsize,
    write: AtomicUsize,
}
impl Ring {
    fn new(n: usize) -> Self {
        Self {
            data: (0..n).map(|_| AtomicU32::new(0)).collect(),
            read: AtomicUsize::new(0),
            write: AtomicUsize::new(0),
        }
    }
    fn available(&self) -> usize {
        self.write
            .load(Acquire)
            .wrapping_sub(self.read.load(Acquire))
    }
    fn push(&self, v: f32) -> bool {
        let w = self.write.load(Relaxed);
        if w.wrapping_sub(self.read.load(Acquire)) >= self.data.len() {
            return false;
        }
        self.data[w % self.data.len()].store(v.to_bits(), Relaxed);
        self.write.store(w.wrapping_add(1), Release);
        true
    }
    fn pop(&self) -> f32 {
        let r = self.read.load(Relaxed);
        let v = f32::from_bits(self.data[r % self.data.len()].load(Relaxed));
        self.read.store(r.wrapping_add(1), Release);
        v
    }

    fn buffered_offset(&self, history_start: usize, written_until: f64, target: f64,
        rate: usize, channels: usize, eof: bool) -> Option<usize> {
        let frames = ((written_until - target) * rate as f64).round();
        if frames < (if eof { 1. } else { rate as f64 * 0.05 }) { return None; }
        let write = self.write.load(Acquire);
        let offset = write.checked_sub((frames as usize).checked_mul(channels)?)?;
        (offset >= history_start.max(write.saturating_sub(self.data.len()))).then_some(offset)
    }
}
struct Session {
    cancel: Arc<AtomicBool>,
    began: std::time::Instant,
    first_frame: AtomicBool,
    first_micros: AtomicU64,
    #[cfg(dev)]
    first_reported: AtomicBool,
    #[cfg(dev)]
    seek_reported: AtomicU64,
    paused: AtomicBool,
    looping: AtomicBool,
    connected: AtomicBool,
    seek_generation: Arc<AtomicU64>,
    seek_target: AtomicU64,
    seek_request: Mutex<()>,
    seek_started: AtomicU64,
    seek_audio: AtomicU64,
    seek_micros: AtomicU64,
    reset_generation: AtomicU64,
    reset_read: AtomicUsize,
    flushed_generation: AtomicU64,
    output_failed: OnceLock<Arc<AtomicBool>>,
    ready: AtomicBool,
    eof: AtomicBool,
    position: AtomicU64,
    duration: AtomicU64,
    buffered: AtomicU64,
    underruns: AtomicU64,
    error: Mutex<Option<PlaybackIssue>>,
    state: State,
    id: String,
}
impl Session {
    fn request_seek(&self, position: f64) {
        let _guard = self.seek_request.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        self.publish_seek(position);
    }
    fn publish_seek(&self, position: f64) {
        self.seek_target.store(position.to_bits(), Relaxed);
        self.seek_started.store(self.began.elapsed().as_micros() as u64, Relaxed);
        self.seek_micros.store(0, Relaxed);
        self.seek_generation.fetch_add(1, Release);
    }

    fn ended(&self) -> bool {
        self.flushed_generation.load(Acquire) == self.seek_generation.load(Acquire)
            && self.eof.load(Acquire) && f64::from_bits(self.buffered.load(Relaxed)) <= 0.
    }

    fn issue(&self) -> Option<PlaybackIssue> {
        self.error.lock().unwrap_or_else(std::sync::PoisonError::into_inner).or_else(|| {
            (!self.ended() && self.output_failed.get().is_some_and(|failed| failed.load(Acquire)))
                .then_some(PlaybackIssue::Output)
        })
    }

    fn retry_offset(&self) -> f64 {
        if self.seek_generation.load(Acquire) == 0 {
            f64::from_bits(self.position.load(Relaxed))
        } else {
            f64::from_bits(self.seek_target.load(Relaxed))
        }
    }
}

fn watch_deadline(session: &Arc<Session>, generation: u64) {
    let weak = Arc::downgrade(session);
    producer_runtime().spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        let Some(session) = weak.upgrade() else { return; };
        let _request = session.seek_request.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if session.cancel.load(Acquire) || session.seek_generation.load(Acquire) != generation || session.ended() { return; }
        let ready = if session.paused.load(Acquire) { session.ready.load(Acquire) }
            else if generation == 0 { session.first_frame.load(Acquire) }
            else { session.seek_audio.load(Acquire) == generation };
        if !ready {
            session.error.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get_or_insert(PlaybackIssue::Timeout);
            session.cancel.store(true, Release);
        }
    });
}
#[derive(Clone)]
pub struct StreamingPlayer {
    current: Arc<Mutex<Option<Arc<Session>>>>,
    volume: Arc<AtomicU32>,
    engine: Arc<Mutex<Option<Arc<Engine>>>>,
}
impl Default for StreamingPlayer {
    fn default() -> Self {
        Self {
            current: Default::default(),
            volume: Arc::new(AtomicU32::new(0.75_f32.to_bits())),
            engine: Default::default(),
        }
    }
}
impl StreamingPlayer {
    pub fn active(&self) -> bool {
        self.current.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
    }
    pub fn stop(&self) {
        if let Some(s) = self.current.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take() {
            s.cancel.store(true, Release);
        }
    }
    pub fn start(&self, state: State, id: String, offset: f64) -> Result<()> {
        let existing = self.current.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(active) = existing.filter(|s| s.id == id && !s.cancel.load(Acquire) && s.issue().is_none()) {
            active.paused.store(false, Release);
            // Repeated play for the same immutable sample can reuse the decoder,
            // buffered audio and capability. A duplicate click during the
            // matching initial request leaves that request in flight.
            let same_pending_start = !active.first_frame.load(Acquire)
                && f64::from_bits(active.seek_target.load(Relaxed)) == offset;
            if !same_pending_start {
                active.request_seek(offset);
                watch_deadline(&active, active.seek_generation.load(Acquire));
            }
            return Ok(());
        }
        self.stop();
        let runtime = producer_runtime();
        let session = Arc::new(Session {
            cancel: Arc::new(AtomicBool::new(false)),
            began: std::time::Instant::now(),
            first_frame: AtomicBool::new(false),
            first_micros: AtomicU64::new(0),
            #[cfg(dev)]
            first_reported: AtomicBool::new(false),
            #[cfg(dev)]
            seek_reported: AtomicU64::new(0),
            paused: AtomicBool::new(false),
            looping: AtomicBool::new(false),
            connected: AtomicBool::new(false),
            seek_generation: Arc::new(AtomicU64::new(0)),
            seek_target: AtomicU64::new(offset.to_bits()),
            seek_request: Mutex::new(()),
            seek_started: AtomicU64::new(0),
            seek_audio: AtomicU64::new(0),
            seek_micros: AtomicU64::new(0),
            reset_generation: AtomicU64::new(0),
            reset_read: AtomicUsize::new(0),
            flushed_generation: AtomicU64::new(0),
            output_failed: OnceLock::new(),
            ready: AtomicBool::new(false),
            eof: AtomicBool::new(false),
            position: AtomicU64::new(offset.to_bits()),
            duration: AtomicU64::new(0),
            buffered: AtomicU64::new(0),
            underruns: AtomicU64::new(0),
            error: Mutex::new(None),
            state,
            id,
        });
        *self.current.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(session.clone());
        let volume = self.volume.clone();
        let engine = self.engine.clone();
        let worker = session.clone();
        let spawned = std::thread::Builder::new()
            .name("r9-stream-producer".into())
            .spawn(move || {
                let result = produce(worker.clone(), volume, engine, runtime, offset);
                if let Err(e) = result {
                    if !worker.cancel.load(Acquire) {
                        *worker.error.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(PlaybackIssue::classify(&e, PlaybackIssue::Unknown));
                    }
                }
            });
        if let Err(error) = spawned {
            *session.error.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(PlaybackIssue::Unknown);
            return Err(error.into());
        }
        watch_deadline(&session, 0);
        Ok(())
    }
    pub fn control(&self, action: &str, value: Option<f64>) -> Result<()> {
        let s = self.current.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(s) = s else { return Ok(()) };
        match action {
            "pause" => s.paused.store(true, Release),
            "play" => {
                if s.issue().is_some() {
                    self.start(s.state.clone(), s.id.clone(), s.retry_offset())?;
                } else if s.ended() {
                    s.paused.store(false, Release);
                    s.request_seek(0.);
                } else {
                    s.paused.store(false, Release);
                }
            }
            "toggle" => {
                if s.issue().is_some() {
                    self.start(s.state.clone(), s.id.clone(), s.retry_offset())?;
                } else if s.ended() {
                    s.paused.store(false, Release);
                    s.request_seek(0.);
                } else {
                    s.paused.fetch_xor(true, AcqRel);
                }
            }
            "stop" => self.stop(),
            "seek" => {
                let v = value.unwrap_or(0.);
                ensure!(v.is_finite() && v >= 0., "Invalid seek");
                let duration = f64::from_bits(s.duration.load(Acquire));
                let target = if duration > 0. { v.min(duration) } else { v };
                if s.issue().is_some() {
                    self.start(s.state.clone(), s.id.clone(), target)?;
                } else {
                    s.request_seek(target);
                    watch_deadline(&s, s.seek_generation.load(Acquire));
                }
            }
            "volume" => {
                let v = value.unwrap_or(0.75);
                ensure!(v.is_finite(), "Invalid volume");
                self.volume
                    .store((v.clamp(0., 1.) as f32).to_bits(), Relaxed);
            }
            "loop" => s.looping.store(value.unwrap_or(0.) != 0., Release),
            _ => anyhow::bail!("Unknown player command"),
        };
        Ok(())
    }
    pub fn status(&self) -> Option<crate::playback::Status> {
        let s = self.current.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()?;
        let issue = s.issue();
        let buffered = f64::from_bits(s.buffered.load(Relaxed));
        let generation = s.seek_generation.load(Acquire);
        let seeking = s.flushed_generation.load(Acquire) != generation
            || (generation > 0 && !s.ready.load(Acquire) && !s.eof.load(Acquire));
        let ended = s.ended() && !seeking;
        let first_micros = s.first_micros.load(Acquire);
        let first_audio_ms = (first_micros > 0).then_some(first_micros as f64 / 1000.);
        let seek_audio_ms = (generation > 0 && s.seek_audio.load(Acquire) == generation)
            .then(|| s.seek_micros.load(Relaxed) as f64 / 1000.);
        #[cfg(dev)]
        if let Some(ms) = first_audio_ms {
            if !s.first_reported.swap(true, Relaxed) && r9_cloud_library::env::var_os("TRACE_LISTEN").is_some() {
                eprintln!("listen firstAudioMs={ms:.1} bufferedSeconds={buffered:.3}");
            }
        }
        #[cfg(dev)]
        if let Some(ms) = seek_audio_ms {
            if s.seek_reported.swap(generation, Relaxed) != generation && r9_cloud_library::env::var_os("TRACE_LISTEN").is_some() {
                eprintln!("listen seekAudioMs={ms:.1} bufferedSeconds={buffered:.3}");
            }
        }
        Some(crate::playback::Status {
            request_id: 0,
            first_audio_ms,
            seek_audio_ms,
            playing: !seeking && s.ready.load(Acquire) && !s.paused.load(Acquire) && !ended && issue.is_none(),
            looping: s.looping.load(Acquire),
            position: f64::from_bits(if seeking { s.seek_target.load(Relaxed) } else { s.position.load(Relaxed) }),
            duration: f64::from_bits(s.duration.load(Relaxed)),
            volume: f32::from_bits(self.volume.load(Relaxed)),
            sample_id: s.id.clone(),
            error: issue.map(|issue| issue.to_string()),
            error_kind: issue,
            state: if issue.is_some() {
                "error"
            } else if seeking {
                "seeking"
            } else if ended {
                "ended"
            } else if s.paused.load(Acquire) {
                "paused"
            } else if !s.connected.load(Acquire) {
                "connecting"
            } else if !s.ready.load(Acquire) {
                "buffering"
            } else {
                "playing"
            }
            .into(),
            buffered_seconds: buffered,
            underruns: s.underruns.load(Relaxed),
        })
    }
}
fn produce(
    s: Arc<Session>,
    volume: Arc<AtomicU32>,
    engine: Arc<Mutex<Option<Arc<Engine>>>>,
    runtime: tokio::runtime::Handle,
    offset: f64,
) -> Result<()> {
    let record = s.state.library.record(&s.id).map_err(|_| PlaybackIssue::Media)?;
    let ext = std::path::Path::new(&record.sample.filename)
        .extension()
        .and_then(|x| x.to_str())
        .unwrap_or("")
        .to_owned();
    let source = runtime.block_on(async { tokio::select! {
        source=crate::listen_source::ListenSource::open(s.state.clone(),s.id.clone(),s.cancel.clone())=>source,
        _=crate::listen_source::cancelled(&s.cancel)=>anyhow::bail!("Playback cancelled"),
    } }).map_err(|error| PlaybackIssue::classify(&error, PlaybackIssue::Service))?;
    s.connected.store(true, Release);
    let read_issue = source.read_issue();
    let media_issue = |_: anyhow::Error| read_issue.lock().unwrap_or_else(std::sync::PoisonError::into_inner).unwrap_or(PlaybackIssue::Media);
    let codec_start = source.codec_start();
    let source = SharedSource(Arc::new(Mutex::new(source)));
    let open_decoder = || -> Result<PacketDecoder> {
        use std::io::{Seek, SeekFrom};
        let mut input = source.clone();
        input.seek(SeekFrom::Start(0))?;
        if let Some(start) = codec_start {
            PacketDecoder::new_at(Box::new(input), &ext, start)
        } else {
            PacketDecoder::new(Box::new(input), &ext)
        }
    };
    // Leave initial probing uninterrupted. A seek submitted during probe is picked up
    // before playback starts, once the format and duration are known.
    let mut decoder = open_decoder().map_err(media_issue)?;
    let duration = if decoder.duration > 0. { decoder.duration } else { record.sample.duration };
    s.duration.store(duration.to_bits(), Release);
    if offset > 0. && (duration <= 0. || offset < duration) {
        decoder.seek(offset).map_err(media_issue)?;
    }
    source.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).set_seek(s.seek_generation.clone(), 0);
    let engine = {
        let mut slot = engine.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if s.cancel.load(Acquire) { return Ok(()); }
        recover_output(&mut slot, |engine| engine.failed.load(Acquire), || {
            match Engine::open(volume) {
                Ok(engine) => Ok(Arc::new(engine)),
                Err(error) => {
                    tracing::warn!(%error, "Could not open streaming audio output");
                    Err(PlaybackIssue::Output.into())
                }
            }
        })?.clone()
    };
    let _ = s.output_failed.set(engine.failed.clone());
    ensure!(!engine.failed.load(Acquire), PlaybackIssue::Output);
    let channels = engine.channels;
    let rate = engine.rate;
    let ring = Arc::new(Ring::new(rate * channels * 10));
    let mut voice = Voice { ring: ring.clone(), session: s.clone() };
    loop {
        if s.cancel.load(Acquire) { return Ok(()); }
        ensure!(!engine.failed.load(Acquire), PlaybackIssue::Output);
        match engine.pending.push(voice) {
            Ok(()) => break,
            Err(v) => { voice = v; std::thread::sleep(std::time::Duration::from_millis(2)); }
        }
    }
    let mut phase = 0.0_f64;
    let mut generation = 0;
    let mut reopen = false;
    let mut end = offset > 0. && duration > 0. && offset >= duration;
    let mut written_until = offset;
    let mut history_start = 0;
    'render: while !s.cancel.load(Acquire) {
        ensure!(!engine.failed.load(Acquire), PlaybackIssue::Output);
        let requested = s.seek_generation.load(Acquire);
        if requested != generation {
            generation = requested;
            s.ready.store(false, Release);
            s.eof.store(false, Release);
            let target = f64::from_bits(s.seek_target.load(Relaxed));
            let buffered = ring.buffered_offset(history_start, written_until, target, rate, channels, end);
            let write = ring.write.load(Acquire);
            s.reset_read.store(buffered.unwrap_or(write), Relaxed);
            s.reset_generation.store(generation, Release);
            while s.flushed_generation.load(Acquire) != generation {
                if s.cancel.load(Acquire) { break 'render; }
                if s.seek_generation.load(Acquire) != generation { continue 'render; }
                ensure!(!engine.failed.load(Acquire), PlaybackIssue::Output);
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            s.position.store(target.to_bits(), Release);
            if buffered.is_some() {
                s.ready.store(true, Release);
                if end { continue 'render; }
            } else {
                history_start = write;
            }
            // Reposition the decoder at the buffered end, while the callback
            // can already play from the retained PCM.
            let decode_at = if buffered.is_some() { written_until } else { target };
            source.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).set_seek(s.seek_generation.clone(), generation);
            let jump = (|| -> Result<()> {
                if reopen { decoder = open_decoder()?; }
                if duration <= 0. || decode_at < duration { decoder.seek(decode_at)?; }
                Ok(())
            })();
            if s.seek_generation.load(Acquire) != generation {
                reopen = jump.is_err();
                continue 'render;
            }
            jump.map_err(media_issue)?;
            reopen = false;
            phase = 0.;
            written_until = decode_at;
            end = duration > 0. && decode_at >= duration;
        }

        if end {
            if !s.eof.load(Acquire) {
                s.duration.store(written_until.to_bits(), Relaxed);
                s.buffered.store((ring.available() as f64 / (rate * channels) as f64).to_bits(), Relaxed);
                s.eof.store(true, Release);
                s.ready.store(true, Release);
            }
            if ring.available() < channels && s.looping.load(Acquire) && !s.paused.load(Acquire) {
                let _guard = s.seek_request.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if s.seek_generation.load(Acquire) == generation { s.publish_seek(0.); }
            } else {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            continue;
        }

        let packet = decoder.packet();
        if s.seek_generation.load(Acquire) != generation {
            reopen = packet.is_err() || read_issue.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some();
            continue;
        }
        let Some(packet) = packet.map_err(media_issue)? else {
            if let Some(issue) = *read_issue.lock().unwrap_or_else(std::sync::PoisonError::into_inner) { return Err(issue.into()); }
            end = true;
            continue;
        };
        let frames = packet.frames();
        let step = packet.sample_rate as f64 / rate as f64;
        while phase < frames as f64 {
            while ring.available() + channels > ring.data.len() {
                if s.cancel.load(Acquire) { break 'render; }
                if s.seek_generation.load(Acquire) != generation { continue 'render; }
                ensure!(!engine.failed.load(Acquire), PlaybackIssue::Output);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            if s.cancel.load(Acquire) { break 'render; }
            if s.seek_generation.load(Acquire) != generation { continue 'render; }
            let a = phase as usize;
            let b = (a + 1).min(frames - 1);
            let fraction = phase.fract() as f32;
            for c in 0..channels {
                let c = c.min(packet.channels as usize - 1);
                let v = packet.samples[a * packet.channels as usize + c] * (1. - fraction)
                    + packet.samples[b * packet.channels as usize + c] * fraction;
                ring.push(if v.is_finite() { v } else { 0. });
            }
            phase += step;
            written_until += 1. / rate as f64;
            if !s.ready.load(Relaxed) {
                let underruns = s.underruns.load(Relaxed).min(5) as usize;
                let milliseconds = if generation > 0 && s.seek_audio.load(Acquire) != generation {
                    80
                } else {
                    300 + 180 * underruns
                };
                if ring.available() >= rate * channels * milliseconds / 1000 {
                    s.ready.store(true, Release);
                }
            }
        }
        phase -= frames as f64;
    }
    Ok(())
}

#[derive(Clone)]
struct SharedSource(Arc<Mutex<crate::listen_source::ListenSource>>);
impl std::io::Read for SharedSource {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).read(out)
    }
}
impl std::io::Seek for SharedSource {
    fn seek(&mut self, position: std::io::SeekFrom) -> std::io::Result<u64> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).seek(position)
    }
}
impl r9_cloud_library::audio::MediaSource for SharedSource {
    fn is_seekable(&self) -> bool { true }
    fn byte_len(&self) -> Option<u64> { self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).byte_len() }
}
struct Voice { ring: Arc<Ring>, session: Arc<Session> }
struct Engine {
    pending: Arc<crossbeam_queue::ArrayQueue<Voice>>,
    failed: Arc<AtomicBool>,
    closed: Arc<AtomicBool>,
    channels: usize,
    rate: usize,
}
impl Drop for Engine {
    fn drop(&mut self) {
        self.closed.store(true, Release);
    }
}
impl Engine {
    fn open(volume: Arc<AtomicU32>) -> Result<Self> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        std::thread::Builder::new().name("r9-stream-output".into()).spawn(move || {
            let initialized = (|| -> Result<_> {
                let device = cpal::default_host().default_output_device()
                    .ok_or_else(|| anyhow::anyhow!("No audio output device"))?;
                let supported = device.default_output_config()?;
                let format = supported.sample_format();
                let config: cpal::StreamConfig = supported.into();
                ensure!(config.channels > 0 && config.channels <= 8 && (1..=384000).contains(&config.sample_rate.0), "Unsupported output configuration");
                let pending = Arc::new(crossbeam_queue::ArrayQueue::new(8));
                let retired = Arc::new(crossbeam_queue::ArrayQueue::new(16));
                let failed = Arc::new(AtomicBool::new(false));
                let stream = match format {
                    cpal::SampleFormat::F32 => output::<f32>(&device, &config, pending.clone(), retired.clone(), failed.clone(), volume)?,
                    cpal::SampleFormat::I16 => output::<i16>(&device, &config, pending.clone(), retired.clone(), failed.clone(), volume)?,
                    cpal::SampleFormat::U16 => output::<u16>(&device, &config, pending.clone(), retired.clone(), failed.clone(), volume)?,
                    _ => anyhow::bail!("Unsupported output format"),
                };
                stream.play()?;
                let closed = Arc::new(AtomicBool::new(false));
                Ok((stream, Engine { pending, failed, closed, channels: config.channels as usize, rate: config.sample_rate.0 as usize }, retired))
            })();
            match initialized {
                Ok((stream, engine, retired)) => {
                    let failed = engine.failed.clone();
                    let closed = engine.closed.clone();
                    let pending = engine.pending.clone();
                    if tx.send(Ok(engine)).is_err() { return; }
                    while !failed.load(Acquire) && !closed.load(Acquire) {
                        while let Some(voice) = retired.pop() { drop(voice); }
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    // CoreAudio and both queues are retired on the owner thread.
                    drop(stream);
                    while let Some(voice) = pending.pop() { drop(voice); }
                    while let Some(voice) = retired.pop() { drop(voice); }
                }
                Err(e) => { let _ = tx.send(Err(e.to_string())); }
            }
        })?;
        rx.recv()?.map_err(anyhow::Error::msg)
    }
}
// Only the callback produces retired entries. Never destroy a voice on the audio thread.
fn advance_voice<T>(current: &mut Option<T>, pending: &crossbeam_queue::ArrayQueue<T>,
    retired: &crossbeam_queue::ArrayQueue<T>, cancelled: impl Fn(&T) -> bool) -> bool {
    let mut changed = false;
    for _ in 0..8 {
        if retired.is_full() { break; }
        let Some(next) = pending.pop() else { break; };
        if cancelled(&next) {
            let _ = retired.push(next);
            continue;
        }
        if let Some(old) = current.replace(next) { let _ = retired.push(old); }
        changed = true;
    }
    changed
}

fn output<T: cpal::SizedSample + cpal::FromSample<f32>>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    pending: Arc<crossbeam_queue::ArrayQueue<Voice>>,
    retired: Arc<crossbeam_queue::ArrayQueue<Voice>>,
    failed: Arc<AtomicBool>,
    volume: Arc<AtomicU32>,
) -> Result<cpal::Stream> {
    let channels = config.channels as usize;
    let rate = config.sample_rate.0 as f64;
    let mut current: Option<Voice> = None;
    let mut fade = 0.0_f32;
    Ok(device.build_output_stream(config, move |out: &mut [T], _| {
        if advance_voice(&mut current, &pending, &retired, |v| v.session.cancel.load(Acquire)) {
            fade = 0.;
        }
        if current.as_ref().is_some_and(|v| v.session.cancel.load(Acquire)) && !retired.is_full() {
            if let Some(old) = current.take() { let _ = retired.push(old); }
        }
        let Some(voice) = current.as_ref() else { out.fill(T::from_sample(0.)); return; };
        let s = &voice.session;
        let ring = &voice.ring;
        let generation = s.seek_generation.load(Acquire);
        if s.flushed_generation.load(Acquire) != generation {
            out.fill(T::from_sample(0.));
            // Only the consumer advances read. The producer won't push again until it
            // has observed this acknowledgement for the current generation.
            if s.reset_generation.load(Acquire) == generation {
                ring.read.store(s.reset_read.load(Relaxed), Release);
                s.buffered.store(0, Relaxed);
                fade = 0.;
                s.flushed_generation.store(generation, Release);
            }
            return;
        }
        let mut position = f64::from_bits(s.position.load(Acquire));
        let gain = f32::from_bits(volume.load(Relaxed));
        let mut underrun = false;
        for frame in out.chunks_mut(channels) {
            frame.fill(T::from_sample(0.));
            if s.cancel.load(Acquire) || s.paused.load(Acquire) || !s.ready.load(Acquire)
                || s.seek_generation.load(Acquire) != generation {
                continue;
            }
            if ring.available() < channels {
                if !s.eof.load(Acquire) {
                    underrun = true;
                    s.ready.store(false, Release);
                }
                continue;
            }
            fade = (fade + (1.0 / (rate * 0.005)) as f32).min(1.0);
            for v in frame {
                *v = T::from_sample((ring.pop() * gain * fade).clamp(-1., 1.));
            }
            if !s.first_frame.load(Relaxed) {
                s.first_micros.store(s.began.elapsed().as_micros().max(1) as u64, Release);
                s.first_frame.store(true, Release);
            }
            if generation > 0 && s.seek_audio.load(Relaxed) != generation {
                let micros = s.began.elapsed().as_micros().max(1) as u64;
                s.seek_micros.store(micros.saturating_sub(s.seek_started.load(Relaxed)), Relaxed);
                s.seek_audio.store(generation, Release);
            }
            position += 1. / rate;
        }
        if underrun { s.underruns.fetch_add(1, Relaxed); }
        s.position.store(position.to_bits(), Relaxed);
        s.buffered.store((ring.available() as f64 / (rate * channels as f64)).to_bits(), Relaxed);

    }, move |_| { failed.store(true, Release); }, None)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn late_cancelled_producer_cannot_replace_latest_voice() {
        let pending = crossbeam_queue::ArrayQueue::new(8);
        let retired = crossbeam_queue::ArrayQueue::new(16);
        let mut current = Some((1, false));
        pending.push((3, false)).unwrap();
        pending.push((2, true)).unwrap(); // Earlier request finished after the latest one.
        assert!(advance_voice(&mut current, &pending, &retired, |v| v.1));
        assert_eq!(current, Some((3, false)));
        assert_eq!(retired.pop(), Some((1, false)));
        assert_eq!(retired.pop(), Some((2, true)));
    }

    #[test]
    fn buffered_seek_uses_retained_frames_and_respects_discontinuities() {
        let ring = Ring::new(2000);
        ring.write.store(2400, Release);
        ring.read.store(1600, Release);
        assert_eq!(ring.buffered_offset(800, 1., 0.5, 1000, 2, false), Some(1400));
        assert_eq!(ring.buffered_offset(1500, 1., 0.5, 1000, 2, false), None);
        assert_eq!(ring.buffered_offset(800, 1., 1.1, 1000, 2, false), None);
        assert_eq!(ring.buffered_offset(800, 1., 0.98, 1000, 2, false), None);
        assert_eq!(ring.buffered_offset(800, 1., 0.98, 1000, 2, true), Some(2360));
    }
    #[test]
    fn retirement_backpressure_preserves_current_and_pending_voices() {
        let pending = crossbeam_queue::ArrayQueue::new(8);
        let retired = crossbeam_queue::ArrayQueue::new(1);
        let mut current = Some(1);
        retired.push(0).unwrap();
        pending.push(2).unwrap();
        assert!(!advance_voice(&mut current, &pending, &retired, |_| false));
        assert_eq!(current, Some(1));
        assert_eq!(pending.pop(), Some(2));
    }
    #[test]
    #[ignore = "requires an active Dev session, selected published IDs and a real output device"]
    fn live_playback_batch_reports_start_and_seek_deadlines() {
        use r9_cloud_library::{Library, LibraryConfig};
        use std::{path::PathBuf, time::{Duration, Instant}};
        let selected = std::fs::read_to_string(r9_cloud_library::env::var("LISTEN_TEST_BATCH").unwrap()).unwrap();
        let library = Library::open(LibraryConfig {
            data_dir: PathBuf::from(r9_cloud_library::env::var("LISTEN_TEST_DATA").unwrap()),
            music_dir: PathBuf::from(r9_cloud_library::env::var("LISTEN_TEST_MUSIC").unwrap()),
            min_free_bytes: 0,
        }).unwrap();
        let state = State { library, player: crate::playback::Player::new(), http: crate::remote::client(),
            preview_gate: Default::default(), download_gate: Default::default(), catalog_gate: Default::default(), drag: Default::default() };
        producer_runtime().block_on(crate::listen_source::warm_connection(state.http.clone()));
        let player = StreamingPlayer::default();
        player.control("volume", Some(0.)).unwrap();
        let wait = |seek: bool| {
            let began = Instant::now();
            loop {
                let status = player.status().ok_or("player inactive".to_owned())?;
                if let Some(error) = status.error { return Err(error); }
                let first = if seek { status.seek_audio_ms } else { status.first_audio_ms };
                if let Some(ms) = first { return Ok((ms, status.duration, status.underruns)); }
                if began.elapsed() >= Duration::from_secs(5) { return Err("5 second deadline".into()); }
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        for (index, line) in selected.lines().enumerate() {
            let (kind, id) = line.split_once('|').unwrap();
            let passes: &[&str] = if index < 12 { &["first", "repeat"] } else { &["first"] };
            for (pass_index, pass) in passes.iter().enumerate() {
                player.start(state.clone(), id.into(), 0.).unwrap();
                let initial = wait(false);
                println!("batch index={} kind={kind} pass={pass} start={initial:?}", index + 1);
                if let Ok((_, duration, _)) = initial {
                    if duration > 0.1 {
                        let fraction = [0.1, 0.5, 0.9][(index / 3 + pass_index) % 3];
                        player.control("seek", Some(fraction * duration)).unwrap();
                        let result = wait(true);
                        println!("batch index={} kind={kind} pass={pass} seek={fraction} result={result:?}", index + 1);
                    }
                }
                player.stop();
            }
            // Stagger enough to fit the playback grant limiter during a fast cache pass.
            std::thread::sleep(Duration::from_secs(if index < 12 { 2 } else { 1 }));
        }
    }

    #[test]
    #[ignore = "requires signed-in active account, live media service and audio output; explicit opt-in"]
    fn live_original_stream_plays_past_twelve_seconds_and_seeks_without_audio_files() {
        use r9_cloud_library::{Library, LibraryConfig};
        use std::{
            path::PathBuf,
            time::{Duration, Instant},
        };
        let data = PathBuf::from(
            r9_cloud_library::env::var("LISTEN_TEST_DATA")
                .expect("explicit data directory required"),
        );
        let id = r9_cloud_library::env::var("LISTEN_TEST_ID").expect("explicit sample ID required");
        fn audio_files(root: &std::path::Path) -> Vec<(PathBuf, u64)> {
            let mut files = vec![];
            if let Ok(entries) = std::fs::read_dir(root) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        files.extend(audio_files(&path))
                    } else if matches!(
                        path.extension()
                            .and_then(|e| e.to_str())
                            .unwrap_or("")
                            .to_ascii_lowercase()
                            .as_str(),
                        "wav" | "aif" | "aiff" | "flac" | "mp3" | "ogg" | "part"
                    ) {
                        files.push((path, entry.metadata().unwrap().len()));
                    }
                }
            }
            files.sort();
            files
        }
        let library = Library::open(LibraryConfig {
            data_dir: data.clone(),
            music_dir: PathBuf::from(
                r9_cloud_library::env::var("LISTEN_TEST_MUSIC")
                    .expect("explicit music directory required"),
            ),
            min_free_bytes: 0,
        })
        .unwrap();
        let before = audio_files(&data);
        let vault = library.stats().unwrap().vault_path;
        let before_vault = audio_files(std::path::Path::new(&vault));
        let state = State {
            library,
            player: crate::playback::Player::new(),
            http: crate::remote::client(),
            preview_gate: Default::default(),
            download_gate: Default::default(),
            catalog_gate: Default::default(),
            drag: Default::default(),
        };
        if r9_cloud_library::env::var_os("PRIME_LISTEN").is_some() {
            producer_runtime().block_on(crate::listen_source::warm_connection(state.http.clone()));
        }
        let player = StreamingPlayer::default();
        player.control("volume", Some(0.)).unwrap();
        player.start(state.clone(), id.clone(), 0.).unwrap();
        let required = r9_cloud_library::env::var("LISTEN_TEST_SECONDS")
            .ok()
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(13.);
        assert!((13.0..=3600.0).contains(&required));
        let started = Instant::now();
        loop {
            let status = player.status().unwrap();
            assert!(
                status.error.is_none(),
                "{}",
                status.error.unwrap_or_default()
            );
            assert!(status.buffered_seconds <= 10.1);
            if status.position >= required {
                println!(
                    "live playback: firstAudioMs={:?}, duration={}, underruns={}",
                    status.first_audio_ms, status.duration, status.underruns
                );
                assert!(status.duration > 13.);
                break;
            }
            assert!(
                started.elapsed() < Duration::from_secs(required.ceil() as u64 + 90),
                "playback did not reach requested duration"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        player.control("pause", None).unwrap();
        std::thread::sleep(Duration::from_millis(150));
        let paused = player.status().unwrap().position;
        std::thread::sleep(Duration::from_millis(300));
        assert!((player.status().unwrap().position - paused).abs() < 0.05);
        player.control("seek", Some(2.)).unwrap();
        player.control("play", None).unwrap();
        let seeking = Instant::now();
        loop {
            let status = player.status().unwrap();
            assert!(status.error.is_none(), "seek failed");
            if status.position > 3. && status.seek_audio_ms.is_some() {
                println!(
                    "seekFirstAudioMs={:?}, underruns={}",
                    status.seek_audio_ms, status.underruns
                );
                break;
            }
            assert!(seeking.elapsed() < Duration::from_secs(45), "seek stalled");
            std::thread::sleep(Duration::from_millis(100));
        }
        // Rapid restarts exercise late network/decoder completion and shared output reuse.
        for _ in 0..3 {
            player.start(state.clone(), id.clone(), 0.).unwrap();
            std::thread::sleep(Duration::from_millis(40));
        }
        let switched = Instant::now();
        loop {
            let status = player.status().unwrap();
            assert!(status.error.is_none(), "rapid restart failed: {:?}", status.error);
            if status.position > 1. {
                println!("rapidRestartFirstAudioMs={:?}, underruns={}", status.first_audio_ms, status.underruns);
                break;
            }
            assert!(switched.elapsed() < Duration::from_secs(45), "rapid restart stalled");
            std::thread::sleep(Duration::from_millis(100));
        }
        player.stop();
        assert_eq!(before, audio_files(&data));
        assert_eq!(before_vault, audio_files(std::path::Path::new(&vault)));
        let runtime = producer_runtime();
        runtime.block_on(async {
            let grant = crate::listen_source::playback_grant(&state, &id)
                .await
                .unwrap();
            let url = grant["url"].as_str().unwrap();
            let bytes = grant["bytes"].as_u64().unwrap();
            let head = state
                .http
                .head(url)
                .send()
                .await
                .unwrap_or_else(|_| panic!("Live media connection failed; URL redacted"));
            assert_eq!(head.status(), 200);
            assert_eq!(
                head.headers()["content-length"]
                    .to_str()
                    .unwrap()
                    .parse::<u64>()
                    .unwrap(),
                bytes
            );
            for start in [0, bytes / 2, bytes - 16] {
                let end = start + 15;
                let request = || state.http.get(url).header("Range", format!("bytes={start}-{end}")).send();
                let mut response = request().await
                    .unwrap_or_else(|_| panic!("Live media connection failed; URL redacted"));
                for delay in [300, 600] {
                    if response.status() != 429 { break; }
                    drop(response);
                    tokio::time::sleep(Duration::from_millis(delay)).await;
                    response = request().await
                        .unwrap_or_else(|_| panic!("Live media connection failed; URL redacted"));
                }
                assert_eq!(response.status(), 206);
                assert_eq!(
                    response.headers()["content-range"],
                    format!("bytes {start}-{end}/{bytes}")
                );
                assert_eq!(response.bytes().await.unwrap().len(), 16);
            }
            assert_eq!(
                state
                    .http
                    .get(url)
                    .header("Range", format!("bytes={bytes}-"))
                    .send()
                    .await
                    .unwrap_or_else(|_| panic!("Live media connection failed; URL redacted"))
                    .status(),
                416
            );
        });
        std::thread::sleep(Duration::from_secs(1));
        assert_eq!(before, audio_files(&data));
        assert_eq!(before_vault, audio_files(std::path::Path::new(&vault)));
    }
    #[test]
    fn sync_ui_controls_can_acquire_the_producer_runtime() {
        std::thread::spawn(|| {
            assert!(producer_runtime().block_on(async { true }));
        })
        .join()
        .unwrap();
    }
    #[test]
    fn ring_is_bounded_and_keeps_order_across_threads() {
        let ring = Arc::new(Ring::new(32));
        let producer = ring.clone();
        let t = std::thread::spawn(move || {
            for i in 0..10000 {
                while !producer.push(i as f32) {
                    std::thread::yield_now();
                }
            }
        });
        for i in 0..10000 {
            while ring.available() == 0 {
                std::thread::yield_now();
            }
            assert_eq!(ring.pop(), i as f32);
            assert!(ring.available() <= 32);
        }
        t.join().unwrap();
        assert_eq!(ring.available(), 0);
    }
}
