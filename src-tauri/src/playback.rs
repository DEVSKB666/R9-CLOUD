use crate::playback_issue::PlaybackIssue;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use r9_cloud_library::audio::Audio;
use serde::Serialize;
use std::sync::{
    atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    mpsc::{self, SyncSender},
    Arc, Mutex,
};

enum Command {
    Load { generation: u64, audio: Arc<Audio> },
}

// Cache only healthy outputs. An open failure leaves the slot empty for the next Play.
pub(crate) fn recover_output<T>(
    slot: &mut Option<T>,
    failed: impl FnOnce(&T) -> bool,
    open: impl FnOnce() -> anyhow::Result<T>,
) -> anyhow::Result<&T> {
    if slot.as_ref().is_some_and(failed) {
        *slot = None;
    }
    if slot.is_none() {
        *slot = Some(open()?);
    }
    Ok(slot.as_ref().unwrap())
}

#[derive(Default)]
struct OutputHealth {
    failed: AtomicBool,
    closed: AtomicBool,
}

struct LocalOutput {
    tx: SyncSender<Command>,
    health: Arc<OutputHealth>,
}

impl Drop for LocalOutput {
    fn drop(&mut self) {
        self.health.closed.store(true, Ordering::Release);
    }
}

struct Shared {
    playing: AtomicBool,
    looping: AtomicBool,
    cursor: AtomicU64,
    volume: AtomicU32,
    duration: AtomicU64,
    id: Mutex<String>,
    issue: Mutex<Option<PlaybackIssue>>,
    preparing: AtomicBool,
    generation: AtomicU64,
    loaded: AtomicU64,
    /// False while a progressive preview is still downloading: at the end of the
    /// buffered audio the output holds (silence) instead of ending.
    complete: AtomicBool,
    /// Seconds of audio currently in memory (progressive previews).
    buffered: AtomicU64,
    /// When the current play request started (ns on the monotonic clock below).
    requested_at: AtomicU64,
    /// Click-to-sound latency in ms (f64 bits), `NO_TIME` until measured.
    first_audio: AtomicU64,
}

const NO_TIME: u64 = u64::MAX;

fn monotonic_ns() -> u64 {
    static BASE: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    BASE.get_or_init(std::time::Instant::now).elapsed().as_nanos() as u64
}
#[derive(Clone)]
pub struct Player {
    pub streaming: crate::stream_player::StreamingPlayer,
    output: Arc<Mutex<Option<LocalOutput>>>,
    shared: Arc<Shared>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub request_id: u64,
    pub playing: bool,
    pub looping: bool,
    pub position: f64,
    pub duration: f64,
    pub volume: f32,
    pub sample_id: String,
    pub error: Option<String>,
    pub error_kind: Option<PlaybackIssue>,
    pub state: String,
    pub buffered_seconds: f64,
    pub underruns: u64,
    pub first_audio_ms: Option<f64>,
    pub seek_audio_ms: Option<f64>,
}
impl LocalOutput {
    fn open(shared: Arc<Shared>) -> anyhow::Result<Self> {
        let (tx, rx) = mpsc::sync_channel(8);
        let (retired_tx, retired_rx) = mpsc::sync_channel(16);
        let health = Arc::new(OutputHealth::default());
        let worker = health.clone();
        std::thread::Builder::new()
            .name("r9-audio".into())
            .spawn(move || {
                let opened = (|| -> anyhow::Result<cpal::Stream> {
                    let device = cpal::default_host()
                        .default_output_device()
                        .ok_or_else(|| anyhow::anyhow!("Missing default audio output"))?;
                    let supported = device.default_output_config()?;
                    let format = supported.sample_format();
                    let config: cpal::StreamConfig = supported.into();
                    anyhow::ensure!(
                        config.channels > 0 && config.sample_rate.0 > 0,
                        "Invalid audio output configuration"
                    );
                    let stream = match format {
                        cpal::SampleFormat::F32 => {
                            stream::<f32>(&device, &config, rx, retired_tx, shared, worker.clone())?
                        }
                        cpal::SampleFormat::I16 => {
                            stream::<i16>(&device, &config, rx, retired_tx, shared, worker.clone())?
                        }
                        cpal::SampleFormat::U16 => {
                            stream::<u16>(&device, &config, rx, retired_tx, shared, worker.clone())?
                        }
                        _ => anyhow::bail!("Unsupported audio output sample format"),
                    };
                    stream.play()?;
                    Ok(stream)
                })();
                match opened {
                    Ok(_stream) => {
                        while !worker.closed.load(Ordering::Acquire)
                            && !worker.failed.load(Ordering::Acquire)
                        {
                            match retired_rx.recv_timeout(std::time::Duration::from_millis(250)) {
                                Ok(audio) => drop(audio),
                                Err(mpsc::RecvTimeoutError::Timeout) => {}
                                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                            }
                        }
                    }
                    Err(error) => tracing::warn!(%error, "Could not open local audio output"),
                }
                worker.failed.store(true, Ordering::Release);
            })?;
        Ok(Self { tx, health })
    }
}

impl Player {
    pub fn new() -> Self {
        Self {
            output: Default::default(),
            shared: Arc::new(Shared {
                playing: AtomicBool::new(false),
                looping: AtomicBool::new(false),
                cursor: AtomicU64::new(0_f64.to_bits()),
                volume: AtomicU32::new(0.75_f32.to_bits()),
                duration: AtomicU64::new(0_f64.to_bits()),
                id: Mutex::new(String::new()),
                issue: Mutex::new(None),
                preparing: AtomicBool::new(false),
                generation: AtomicU64::new(0),
                loaded: AtomicU64::new(0),
                complete: AtomicBool::new(true),
                buffered: AtomicU64::new(0_f64.to_bits()),
                requested_at: AtomicU64::new(0),
                first_audio: AtomicU64::new(NO_TIME),
            }),
            streaming: Default::default(),
        }
    }

    /// Open the output device ahead of the first play. A sleeping device (macOS,
    /// Bluetooth) can take seconds to wake; paying that at launch keeps the first
    /// click instant. Failures are ignored here and retried on play.
    pub fn prewarm(&self) {
        let mut slot = self.output.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let _ = recover_output(
            &mut slot,
            |output| output.health.failed.load(Ordering::Acquire),
            || LocalOutput::open(self.shared.clone()),
        );
    }

    /// Start timing a play request (click → first audible frame).
    pub fn mark_requested(&self) {
        self.shared.requested_at.store(monotonic_ns(), Ordering::Release);
        self.shared.first_audio.store(NO_TIME, Ordering::Release);
    }

    pub fn load(&self, audio: Audio, id: String) -> anyhow::Result<()> {
        let duration = audio.duration();
        self.load_with(audio, id, duration, true).map(|_| ())
    }

    /// Start playing the first part of a preview that is still downloading.
    /// `total` is the full duration (from the preview metadata) so the timeline and
    /// seeking cover the whole sound. Returns the generation for [`Self::extend`].
    pub fn load_partial(&self, audio: Audio, id: String, total: f64) -> anyhow::Result<u64> {
        let total = if total.is_finite() && total > audio.duration() { total } else { audio.duration() };
        self.load_with(audio, id, total, false)
    }

    /// Replace the buffer of the current progressive preview with a longer one,
    /// keeping the play position. Ignored once another sound was selected.
    pub fn extend(&self, generation: u64, audio: Audio, complete: bool) {
        if self.shared.generation.load(Ordering::Acquire) != generation {
            return;
        }
        self.shared.buffered.store(audio.duration().to_bits(), Ordering::Release);
        if complete {
            self.shared.duration.store(audio.duration().to_bits(), Ordering::Relaxed);
        }
        let audio = Arc::new(audio);
        let slot = self.output.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(output) = slot.as_ref() else { return };
        // The final buffer must arrive; intermediate ones may be skipped if the
        // audio thread is behind (a newer one follows).
        for _ in 0..if complete { 200 } else { 1 } {
            match output.tx.try_send(Command::Load { generation, audio: audio.clone() }) {
                Ok(()) => break,
                Err(mpsc::TrySendError::Full(_)) => std::thread::sleep(std::time::Duration::from_millis(5)),
                Err(mpsc::TrySendError::Disconnected(_)) => return,
            }
        }
        if complete {
            self.shared.complete.store(true, Ordering::Release);
        }
    }

    fn load_with(&self, audio: Audio, id: String, total: f64, complete: bool) -> anyhow::Result<u64> {
        self.streaming.stop();
        let mut slot = self.output.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let output = recover_output(
            &mut slot,
            |output| output.health.failed.load(Ordering::Acquire),
            || LocalOutput::open(self.shared.clone()).map_err(|_| PlaybackIssue::Output.into()),
        )?;
        let generation = self.shared.generation.fetch_add(1, Ordering::AcqRel) + 1;
        self.shared.duration.store(total.to_bits(), Ordering::Relaxed);
        self.shared.buffered.store(audio.duration().to_bits(), Ordering::Release);
        self.shared.complete.store(complete, Ordering::Release);
        self.shared.cursor.store(0_f64.to_bits(), Ordering::Relaxed);
        *self.shared.id.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = id;
        *self.shared.issue.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        self.shared.preparing.store(false, Ordering::Release);
        self.shared.playing.store(true, Ordering::Release);
        if let Err(error) = output.tx.try_send(Command::Load {
            generation,
            audio: Arc::new(audio),
        }) {
            self.shared.playing.store(false, Ordering::Release);
            return Err(match error {
                mpsc::TrySendError::Disconnected(_) => PlaybackIssue::Output,
                mpsc::TrySendError::Full(_) => PlaybackIssue::Unknown,
            }
            .into());
        }
        Ok(generation)
    }

    pub fn begin_selection(&self, id: String) {
        self.reset_selection(id, None);
        self.shared.preparing.store(true, Ordering::Release);
    }

    pub fn fail_selection(&self, id: String, issue: PlaybackIssue) {
        self.reset_selection(id, Some(issue));
    }

    fn reset_selection(&self, id: String, issue: Option<PlaybackIssue>) {
        self.stop_local();
        self.shared.generation.fetch_add(1, Ordering::AcqRel);
        self.shared
            .duration
            .store(0_f64.to_bits(), Ordering::Relaxed);
        *self.shared.id.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = id;
        *self.shared.issue.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = issue;
    }

    fn stop_local(&self) {
        self.shared.playing.store(false, Ordering::Release);
        self.shared.preparing.store(false, Ordering::Release);
        self.shared.cursor.store(0_f64.to_bits(), Ordering::Relaxed);
    }
    pub fn control(&self, action: &str, value: Option<f64>) -> anyhow::Result<()> {
        if self.streaming.active() {
            return self.streaming.control(action, value);
        }
        match action {
            "play" => self.shared.playing.store(true, Ordering::Release),
            "pause" => self.shared.playing.store(false, Ordering::Release),
            "toggle" => {
                self.shared.playing.fetch_xor(true, Ordering::AcqRel);
            }
            "stop" => self.stop_local(),
            "loop" => self
                .shared
                .looping
                .store(value.unwrap_or(0.0) != 0.0, Ordering::Relaxed),
            "volume" => {
                let v = value.unwrap_or(0.75);
                anyhow::ensure!(v.is_finite(), "Invalid volume");
                self.shared
                    .volume
                    .store((v.clamp(0.0, 1.0) as f32).to_bits(), Ordering::Relaxed);
            }
            "seek" => {
                let v = value.unwrap_or(0.0);
                anyhow::ensure!(v.is_finite(), "Invalid playback position");
                self.shared.cursor.store(
                    v.clamp(
                        0.0,
                        f64::from_bits(self.shared.duration.load(Ordering::Relaxed)),
                    )
                    .to_bits(),
                    Ordering::Relaxed,
                );
            }
            _ => anyhow::bail!("Unknown playback command"),
        }
        Ok(())
    }
    pub fn status(&self) -> Status {
        if let Some(status) = self.streaming.status() {
            return status;
        }
        let sample_id = self.shared.id.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let preparing = self.shared.preparing.load(Ordering::Acquire);
        let failed = !preparing
            && !sample_id.is_empty()
            && self
                .output
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|output| output.health.failed.load(Ordering::Acquire));
        let issue = self
            .shared
            .issue
            .lock()
            .unwrap()
            .or(failed.then_some(PlaybackIssue::Output));
        let loaded = self.shared.loaded.load(Ordering::Acquire)
            == self.shared.generation.load(Ordering::Acquire);
        let playing = issue.is_none() && loaded && self.shared.playing.load(Ordering::Acquire);
        let position = f64::from_bits(self.shared.cursor.load(Ordering::Relaxed));
        let duration = f64::from_bits(self.shared.duration.load(Ordering::Relaxed));
        let state = if issue.is_some() {
            "error"
        } else if playing {
            "playing"
        } else if preparing || (!loaded && self.shared.playing.load(Ordering::Acquire)) {
            "connecting"
        } else if duration > 0. && position >= duration {
            "ended"
        } else {
            "paused"
        };
        Status {
            request_id: 0,
            state: state.into(),
            buffered_seconds: f64::from_bits(self.shared.buffered.load(Ordering::Acquire)),
            underruns: 0,
            first_audio_ms: match self.shared.first_audio.load(Ordering::Acquire) {
                NO_TIME => None,
                bits => Some(f64::from_bits(bits)),
            },
            seek_audio_ms: None,
            playing,
            looping: self.shared.looping.load(Ordering::Relaxed),
            position,
            duration,
            volume: f32::from_bits(self.shared.volume.load(Ordering::Relaxed)),
            sample_id,
            error: issue.map(|issue| issue.to_string()),
            error_kind: issue,
        }
    }
}
fn stream<T: cpal::SizedSample + cpal::FromSample<f32>>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    rx: mpsc::Receiver<Command>,
    retired: SyncSender<Arc<Audio>>,
    shared: Arc<Shared>,
    health: Arc<OutputHealth>,
) -> Result<cpal::Stream, cpal::BuildStreamError> {
    let channels = config.channels as usize;
    let rate = config.sample_rate.0 as f64;
    let mut current: Option<(u64, Arc<Audio>)> = None;
    let errors = health.clone();
    device.build_output_stream(
        config,
        move |output: &mut [T], _| {
            while let Ok(Command::Load { generation, audio }) = rx.try_recv() {
                if let Some((_, old)) = current.replace((generation, audio)) {
                    let _ = retired.try_send(old);
                }
            }
            let generation = shared.generation.load(Ordering::Acquire);
            let Some((loaded, audio)) =
                current.as_ref().filter(|(loaded, _)| *loaded == generation)
            else {
                output.fill(T::from_sample(0.));
                return;
            };
            shared.loaded.store(*loaded, Ordering::Release);
            let mut position = f64::from_bits(shared.cursor.load(Ordering::Relaxed));
            let volume = f32::from_bits(shared.volume.load(Ordering::Relaxed));
            let complete = shared.complete.load(Ordering::Acquire);
            let mut audible = false;
            for frame in output.chunks_mut(channels) {
                for value in frame.iter_mut() {
                    *value = T::from_sample(0.0);
                }
                if health.closed.load(Ordering::Acquire)
                    || health.failed.load(Ordering::Acquire)
                    || shared.generation.load(Ordering::Acquire) != generation
                    || !shared.playing.load(Ordering::Acquire)
                {
                    continue;
                }
                if position >= audio.duration() {
                    if !complete {
                        // Still downloading: hold here until more audio arrives.
                        continue;
                    }
                    if shared.looping.load(Ordering::Relaxed) {
                        position = 0.0;
                    } else {
                        shared.playing.store(false, Ordering::Release);
                        continue;
                    }
                }
                let offset = position * audio.sample_rate as f64;
                let a = (offset as usize).min(audio.frames() - 1);
                let b = (a + 1).min(audio.frames() - 1);
                let fraction = offset.fract() as f32;
                for (c, value) in frame.iter_mut().enumerate() {
                    let channel = c.min(audio.channels as usize - 1);
                    let v = audio.samples[a * audio.channels as usize + channel] * (1.0 - fraction)
                        + audio.samples[b * audio.channels as usize + channel] * fraction;
                    *value = T::from_sample((v * volume).clamp(-1.0, 1.0));
                }
                audible = true;
                position += 1.0 / rate;
            }
            if audible && shared.first_audio.load(Ordering::Relaxed) == NO_TIME {
                let started = shared.requested_at.load(Ordering::Acquire);
                if started > 0 {
                    let ms = monotonic_ns().saturating_sub(started) as f64 / 1e6;
                    shared.first_audio.store(ms.to_bits(), Ordering::Release);
                }
            }
            if shared.generation.load(Ordering::Acquire) == generation
                && !health.closed.load(Ordering::Acquire)
            {
                shared.cursor.store(position.to_bits(), Ordering::Relaxed);
            }
        },
        move |_| {
            errors.failed.store(true, Ordering::Release);
        },
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn output_slot_retries_open_failures_and_keeps_healthy_streams() {
        let mut slot = None;
        let failed = |output: &bool| *output;
        assert!(recover_output(&mut slot, failed, || Err(PlaybackIssue::Output.into())).is_err());
        assert!(!recover_output(&mut slot, failed, || Ok(false)).unwrap());
        assert!(!recover_output(&mut slot, failed, || panic!(
            "healthy output should be reused"
        ))
        .unwrap());
        slot = Some(true);
        assert!(!recover_output(&mut slot, failed, || Ok(false)).unwrap());
    }

    #[test]
    fn starting_the_same_sample_again_clears_its_previous_playback_error() {
        let player = Player::new();
        player.fail_selection("sample".into(), PlaybackIssue::Output);
        assert_eq!(player.status().error_kind, Some(PlaybackIssue::Output));
        player.begin_selection("sample".into());
        let status = player.status();
        assert_eq!(status.sample_id, "sample");
        assert_eq!(status.state, "connecting");
        assert!(status.error_kind.is_none());
    }

    /// End-to-end on this machine: real CDN preview, deliberately slowed download,
    /// real output device. Run with
    /// `R9_PREVIEW_URL=https://preview…/x.flac cargo test -p r9-cloud progressive_preview -- --ignored --nocapture`
    #[test]
    #[ignore = "requires the real output device and network (set R9_PREVIEW_URL)"]
    fn progressive_preview_plays_before_download_and_through_to_the_end() {
        use r9_cloud_library::progressive::{decode_progressive, Growing, Progress};
        let url = std::env::var("R9_PREVIEW_URL").expect("R9_PREVIEW_URL");
        let rt = tokio::runtime::Runtime::new().unwrap();
        let bytes = rt.block_on(async { crate::remote::client().get(&url).send().await.unwrap().bytes().await.unwrap() });
        let player = Player::new();
        player.control("volume", Some(0.0)).unwrap();
        player.mark_requested();
        let started = Instant::now();
        let growing = Growing::new();
        // ~150 KB/s: slow enough that most files are still downloading while playing.
        let feeder = {
            let g = growing.clone();
            let bytes = bytes.to_vec();
            std::thread::spawn(move || {
                for chunk in bytes.chunks(16 * 1024) {
                    g.push(chunk);
                    std::thread::sleep(Duration::from_millis(100));
                }
                g.finish();
                Instant::now()
            })
        };
        let mut generation = None;
        let mut full = 0.0;
        let ext = url.rsplit('.').next().unwrap().to_owned();
        let mut ready_at = None;
        decode_progressive(growing.reader(Duration::from_secs(10)), &ext, 0.25, 1.0, |p| match p {
            Progress::Ready(a) => {
                ready_at = Some(started.elapsed());
                generation = Some(player.load_partial(a, "s".into(), f64::INFINITY).unwrap());
            }
            Progress::More(a) => player.extend(generation.unwrap(), a, false),
            Progress::Complete(a) => {
                full = a.duration();
                player.extend(generation.unwrap(), a, true)
            }
        })
        .unwrap();
        let download_done = feeder.join().unwrap().duration_since(started);
        let deadline = Instant::now() + Duration::from_secs_f64(full + 5.0);
        let mut max_position: f64 = 0.0;
        while Instant::now() < deadline {
            let st = player.status();
            max_position = max_position.max(st.position);
            if st.state == "ended" {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let st = player.status();
        let first = st.first_audio_ms.expect("audio reached the device");
        println!(
            "bytes={} duration={full:.2}s ready={:?} first_audio={first:.0}ms download={download_done:?} ended={} max_pos={max_position:.2}",
            bytes.len(), ready_at.unwrap(), st.state
        );
        let ready_ms = ready_at.unwrap().as_secs_f64() * 1000.0;
        assert!(first - ready_ms < 400.0, "sound follows the first decoded audio promptly");
        if bytes.len() > 200_000 {
            assert!(first < download_done.as_secs_f64() * 1000.0, "large previews start before the download finishes");
        }
        assert_eq!(st.state, "ended", "played through to the end");
        assert!((st.duration - full).abs() < 0.01);
        assert!(max_position >= full - 0.1, "never stopped early at the buffer edge");
    }

    #[test]
    #[ignore = "requires access to the real default output device"]
    fn local_playback_reopens_the_default_device_after_a_failed_stream() {
        fn wait_for_audio(player: &Player, sample: &str) {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let status = player.status();
                assert!(status.error.is_none(), "{:?}", status.error);
                if status.sample_id == sample && status.position > 0.05 {
                    break;
                }
                assert!(Instant::now() < deadline, "No audio frames on {sample}");
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        let player = Player::new();
        player.control("volume", Some(0.)).unwrap();
        let audio = Audio {
            samples: vec![0.05; 44100],
            sample_rate: 44100,
            channels: 1,
        };
        player.load(audio.clone(), "first".into()).unwrap();
        wait_for_audio(&player, "first");
        let original = player
            .output
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .health
            .clone();
        original.failed.store(true, Ordering::Release);
        assert_eq!(player.status().error_kind, Some(PlaybackIssue::Output));
        player.load(audio, "retry".into()).unwrap();
        wait_for_audio(&player, "retry");
        assert!(original.closed.load(Ordering::Acquire));
        assert!(!Arc::ptr_eq(
            &original,
            &player.output.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().unwrap().health
        ));
    }
}
