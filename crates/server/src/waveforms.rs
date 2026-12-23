//! Durable, metadata-only waveform analysis for Owner Pilot.
use crate::{auth::User, error::{ApiError, ApiResult}, AppState};
use anyhow::{ensure, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use axum::{extract::{Path, State}, Json};
use r9_cloud_library::{audio::Audio, stream_decode::PacketDecoder};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;
use std::{collections::HashSet, sync::Mutex, time::{Duration, Instant}};

const BINS: usize = 1024;
const OVERVIEW: usize = 128;
const ACCUMULATOR_BINS: usize = 16384;
pub(crate) const FULL_LIMIT: u64 = 2 * 1024 * 1024 * 1024;
const ELIGIBLE: &str = "s.status='published' AND p.status='published'";

#[derive(Clone, Copy)]
struct Extremes {
    low: f32,
    high: f32,
}

impl Extremes {
    const EMPTY: Self = Self { low: f32::INFINITY, high: f32::NEG_INFINITY };

    fn merge(self, other: Self) -> Self {
        Self { low: self.low.min(other.low), high: self.high.max(other.high) }
    }

    fn encode(self) -> [u8; 2] { [encode_peak(self.low), encode_peak(self.high)] }
}

struct Peaks {
    bins: Vec<Extremes>,
    frames_per_bin: u64,
    frames: u64,
    expected: Option<u64>,
    lanes: usize,
}
impl Peaks {
    fn new(expected: Option<u64>, lanes: usize) -> Self {
        Self { bins: Vec::new(), frames_per_bin: 1, frames: 0, expected, lanes }
    }

    fn add(&mut self, audio: &Audio) -> Result<()> {
        let lanes = self.lanes;
        let channels = usize::from(audio.channels);
        let mut samples = audio.samples.as_slice();
        ensure!(self.expected.is_none_or(|n| self.frames + audio.frames() as u64 <= n), "PCM exceeds declared frames");
        while !samples.is_empty() {
            let (bin, end) = if let Some(frames) = self.expected {
                let count = frames.min(BINS as u64);
                let bin = self.frames * count / frames;
                (bin as usize, ((bin + 1) * frames).div_ceil(count))
            } else {
                if self.bins.len() == ACCUMULATOR_BINS * lanes && self.frames / self.frames_per_bin == ACCUMULATOR_BINS as u64 {
                    for i in 0..ACCUMULATOR_BINS / 2 {
                        for lane in 0..lanes {
                            self.bins[i * lanes + lane] = self.bins[2 * i * lanes + lane]
                                .merge(self.bins[(2 * i + 1) * lanes + lane]);
                        }
                    }
                    self.bins.truncate(ACCUMULATOR_BINS / 2 * lanes);
                    self.frames_per_bin *= 2;
                }
                let bin = self.frames / self.frames_per_bin;
                (bin as usize, (bin + 1) * self.frames_per_bin)
            };
            if bin * lanes == self.bins.len() {
                self.bins.resize(self.bins.len() + lanes, Extremes::EMPTY);
            }
            let frames = ((end - self.frames) as usize).min(samples.len() / channels);
            let (window, rest) = samples.split_at(frames * channels);
            let extrema = &mut self.bins[bin * lanes..(bin + 1) * lanes];
            for frame in window.chunks_exact(channels) {
                for (pair, &value) in extrema.iter_mut().zip(frame) {
                    if value.is_finite() {
                        pair.low = pair.low.min(value);
                        pair.high = pair.high.max(value);
                    }
                }
            }
            self.frames += frames as u64;
            samples = rest;
        }
        Ok(())
    }

    fn finish(&self, resolution: usize) -> Vec<u8> {
        let intervals = self.bins.len() / self.lanes;
        let count = intervals.min(resolution);
        let mut output = Vec::with_capacity(count * self.lanes * 2);
        let mut start = 0;
        for index in 1..=count {
            let end = if self.expected.is_some() || index == count {
                (index * intervals).div_ceil(count)
            } else {
                let frame = (index as u64 * self.frames).div_ceil(count as u64);
                ((frame + self.frames_per_bin / 2) / self.frames_per_bin) as usize
            }.clamp(start + 1, intervals - (count - index));
            for lane in 0..self.lanes {
                let extrema = (start..end).map(|bin| self.bins[bin * self.lanes + lane])
                    .fold(Extremes::EMPTY, Extremes::merge);
                output.extend(extrema.encode());
            }
            start = end;
        }
        output
    }
}

fn encode_peak(value: f32) -> u8 {
    if !value.is_finite() { return 0; }
    (value.abs().min(1.).sqrt().copysign(value) * 127.).round() as i8 as u8
}

fn peak_magnitude(value: u8) -> f32 {
    (f32::from((value as i8).unsigned_abs()) / 127.).powi(2)
}

pub(crate) struct Waveform {
    overview: Vec<u8>,
    detail: Vec<u8>,
    frames: u64,
    rate: u32,
    channels: u16,
    lanes: usize,
}

impl Waveform {
    fn duration(&self) -> f64 { self.frames as f64 / self.rate as f64 }
    fn legacy(&self) -> Vec<u8> {
        self.overview.chunks_exact(self.lanes * 2).flat_map(|bin| {
            let low = bin.iter().step_by(2).map(|v| *v as i8).min().unwrap_or(0);
            let high = bin.iter().skip(1).step_by(2).map(|v| *v as i8).max().unwrap_or(0);
            [low as u8, high as u8]
        }).collect()
    }
}

pub(crate) fn measure(mut decoder: PacketDecoder) -> Result<Waveform> {
    let first = decoder.packet()?.ok_or_else(|| anyhow::anyhow!("No decoded audio for waveform"))?;
    let (rate, channels) = (first.sample_rate, first.channels);
    let lanes = usize::from(channels);
    let mut peaks = Peaks::new(decoder.pcm_frames, lanes);
    peaks.add(&first)?;
    while let Some(packet) = decoder.packet()? {
        ensure!(rate == packet.sample_rate && channels == packet.channels, "Audio format changed within source");
        peaks.add(&packet)?;
    }
    ensure!(peaks.frames > 0 && peaks.expected.is_none_or(|n| n == peaks.frames), "PCM is incomplete");
    Ok(Waveform { overview: peaks.finish(OVERVIEW), detail: peaks.finish(BINS),
        frames: peaks.frames, rate, channels, lanes })
}

/// Decode a local audio file, measure its V4 waveform, and store it in the shared
/// content-addressed cache under `content_key`. Returns the clip's duration in
/// seconds. Used by the Project Library extract worker for project samples; the
/// private `Waveform` fields stay inside this module.
pub(crate) async fn measure_and_store_file(
    s: &AppState,
    content_key: &str,
    path: &std::path::Path,
    extension: &str,
) -> Result<f64> {
    let file = std::fs::File::open(path)?;
    let waveform = measure(PacketDecoder::new(Box::new(file), extension)?)?;
    let duration = waveform.duration();
    let mut tx = s.db.begin().await?;
    sqlx::query("INSERT INTO waveform_peak_cache(content_key,peaks,duration,coverage,rate,channels)
        VALUES($1,$2,$3,$3,$4,$5) ON CONFLICT(content_key) DO NOTHING")
        .bind(content_key).bind(STANDARD.encode(waveform.legacy())).bind(waveform.duration())
        .bind(i64::from(waveform.rate)).bind(i64::from(waveform.channels)).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO waveform_details(content_key,frames,bins,lanes,overview,detail)
        VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT(content_key) DO NOTHING")
        .bind(content_key).bind(waveform.frames as i64)
        .bind((waveform.detail.len() / (2 * waveform.lanes.max(1))) as i64)
        .bind(waveform.lanes as i64).bind(STANDARD.encode(&waveform.overview))
        .bind(STANDARD.encode(&waveform.detail)).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(duration)
}

#[derive(Deserialize)]
pub struct Demand {
    ids: Vec<String>,
    #[serde(default)]
    selected: bool,
}

pub async fn prioritize(State(s): State<AppState>, User(user): User, Json(input): Json<Demand>) -> ApiResult<Json<Value>> {
    if !crate::production::enabled(&s) { return Err(ApiError::not_found()); }
    if input.ids.len() > 16 || input.selected && input.ids.len() != 1 || input.ids.iter().any(|id| !r9_cloud_library::cloud::valid_sha(id)) {
        return Err(ApiError::bad("Invalid waveform batch"));
    }
    crate::catalog_extras::active(&s, &user.sub).await?;
    // The pilot serves one owner. Give selection its own budget so scrolling
    // cannot consume all interactive requests.
    static REQUESTS: Mutex<[Option<Instant>; 2]> = Mutex::new([None, None]);
    {
        let mut requests = REQUESTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let last = &mut requests[usize::from(input.selected)];
        if last.is_some_and(|at| at.elapsed() < Duration::from_millis(150)) {
            return Err(ApiError(axum::http::StatusCode::TOO_MANY_REQUESTS, "RATE_LIMITED", "Waveform requests are busy".into()));
        }
        *last = Some(Instant::now());
    }
    let mut tx = s.db.begin().await?;
    let priority = -crate::routes::now() - if input.selected { 1_000_000_000_000 } else { 0 };
    for id in input.ids.into_iter().collect::<HashSet<_>>() {
        sqlx::query(&format!("INSERT INTO source_jobs(id,kind,payload,next_attempt)
            SELECT 'waveform-v3:' || s.id || ':' || a.version,'waveform-v3',s.id,$2
            FROM samples s JOIN packs p ON p.id=s.pack_id JOIN asset_registry a ON a.id=s.id
            JOIN source_assets sa ON sa.sample_id=s.id WHERE s.id=$1 AND {ELIGIBLE} AND s.bytes<=$3
            ON CONFLICT(id) DO UPDATE SET next_attempt=excluded.next_attempt
            WHERE source_jobs.state='queued' AND source_jobs.next_attempt>excluded.next_attempt
            AND (source_jobs.next_attempt>=0 OR $4=1)"))
            .bind(id).bind(priority).bind(FULL_LIMIT as i64).bind(i64::from(input.selected)).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}

pub async fn status(State(s): State<AppState>, _: crate::rbac::Staff<crate::rbac::perm::Read>) -> ApiResult<Json<Value>> {
    let rows = sqlx::query("SELECT j.state,count(*) AS n FROM source_jobs j JOIN samples s ON s.id=j.payload
        JOIN asset_registry a ON a.id=s.id JOIN packs p ON p.id=s.pack_id
        WHERE j.kind='waveform-v3' AND j.id='waveform-v3:' || s.id || ':' || a.version
        AND s.status='published' AND p.status='published' GROUP BY j.state").fetch_all(&s.db).await?;
    let mut counts = json!({"queued":0,"running":0,"retry":0,"failed":0,"complete":0});
    for row in rows { counts[&row.get::<String,_>("state")] = json!(row.get::<i64,_>("n")); }
    counts["ready"] = counts["complete"].clone();
    let legacy: i64 = sqlx::query_scalar("SELECT count(*) FROM samples s JOIN packs p ON p.id=s.pack_id
        WHERE s.status='published' AND p.status='published' AND s.waveform!='[]'").fetch_one(&s.db).await?;
    counts["legacyReady"] = json!(legacy);
    Ok(Json(counts))
}

pub async fn detail(State(s): State<AppState>, User(user): User, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    if !crate::production::enabled(&s) || !r9_cloud_library::cloud::valid_sha(&id) { return Err(ApiError::not_found()); }
    crate::catalog_extras::active(&s, &user.sub).await?;
    let row = sqlx::query("SELECT d.detail,d.frames,d.bins,d.lanes,w.rate,d.content_key,COALESCE(j.state,'queued') AS job_state
        FROM samples s JOIN packs p ON p.id=s.pack_id JOIN asset_registry a ON a.id=s.id
        LEFT JOIN source_jobs j ON j.id='waveform-v3:' || s.id || ':' || a.version
        LEFT JOIN sample_waveforms sw ON sw.sample_id=s.id LEFT JOIN waveform_details d ON d.content_key=sw.content_key
        LEFT JOIN waveform_peak_cache w ON w.content_key=d.content_key WHERE s.id=$1 AND s.status='published' AND p.status='published'")
        .bind(id).fetch_optional(&s.db).await?.ok_or_else(ApiError::not_found)?;
    let Some(peaks) = row.get::<Option<String>, _>("detail") else {
        let status: String = row.get("job_state");
        return Ok(Json(json!({"status":if status == "failed" {"unavailable"} else {"pending"}})));
    };
    Ok(Json(json!({"status":"ready","waveform":{"peaks":peaks,"frames":row.get::<i64,_>("frames"),
        "rate":row.get::<i64,_>("rate"),"lanes":row.get::<i64,_>("lanes"),"version":row.get::<String,_>("content_key")}})))
}

async fn backfill(s: &AppState) -> Result<()> {
    let pending:i64=sqlx::query_scalar("SELECT count(*) FROM (SELECT 1 FROM source_jobs WHERE kind='waveform-v3' AND state IN ('queued','running','retry') LIMIT 512) q")
        .fetch_one(&s.db).await?;
    if pending>=512{return Ok(())}
    let rows = sqlx::query(&format!("SELECT s.id,a.version FROM samples s JOIN packs p ON p.id=s.pack_id
        JOIN asset_registry a ON a.id=s.id JOIN source_assets sa ON sa.sample_id=s.id
        WHERE {ELIGIBLE}
        AND NOT EXISTS(SELECT 1 FROM source_jobs j WHERE j.id='waveform-v3:' || s.id || ':' || a.version)
        ORDER BY CASE WHEN s.waveform='[]' THEN 0 ELSE 1 END,s.created_at DESC,s.id LIMIT 512"))
        .fetch_all(&s.db).await?;
    if rows.is_empty() { return Ok(()); }
    let mut insert = sqlx::QueryBuilder::<sqlx::Any>::new("INSERT INTO source_jobs(id,kind,payload) ");
    insert.push_values(&rows, |mut values, row| {
        let id = row.get::<String,_>("id");
        let version = row.get::<String,_>("version");
        values.push_bind(format!("waveform-v3:{id}:{version}")).push_bind("waveform-v3").push_bind(id);
    });
    insert.push(" ON CONFLICT(id) DO NOTHING");
    crate::catalog_ingest::execute_pool(&mut insert, &s.db).await?;
    Ok(())
}

async fn persist(s: &AppState, id: &str, version: &str, key: &str, waveform: &Waveform) -> Result<()> {
    let mut tx = s.db.begin().await?;
    let legacy = waveform.legacy().chunks_exact(2).map(|pair| {
        (peak_magnitude(pair[0]).max(peak_magnitude(pair[1])) * 1000.).round() / 1000.
    }).collect::<Vec<_>>();
    let changed = sqlx::query("UPDATE samples SET waveform=$1,duration=$2,sample_rate=$3,channels=$4
        WHERE id=$5 AND status='published' AND EXISTS(SELECT 1 FROM packs p WHERE p.id=samples.pack_id AND p.status='published')
        AND EXISTS(SELECT 1 FROM asset_registry a WHERE a.id=samples.id AND a.version=$6)")
        .bind(json!(legacy).to_string()).bind(waveform.duration()).bind(i64::from(waveform.rate))
        .bind(i64::from(waveform.channels)).bind(id).bind(version).execute(&mut *tx).await?.rows_affected();
    if changed > 0 {
        sqlx::query("INSERT INTO sample_waveforms(sample_id,content_key) VALUES($1,$2)
            ON CONFLICT(sample_id) DO UPDATE SET content_key=excluded.content_key")
            .bind(id).bind(key).execute(&mut *tx).await?;
        crate::sources::event_tx(&mut tx, id, "upsert").await?;
    }
    tx.commit().await?;
    Ok(())
}

pub(crate) async fn busy_playback(s: &AppState) -> bool {
    let Ok(cap) = crate::connections::seal(&s.config, &format!("media-metrics:{}", chrono::Utc::now().timestamp() + 10)) else { return false; };
    let Ok(response) = s.http.get("http://media:8788/internal/metrics").header("x-r9-internal", cap)
        .timeout(Duration::from_millis(350)).send().await else { return false; };
    response.json::<Value>().await.is_ok_and(|v| v["queuedRanges"].as_u64().unwrap_or(0) > 0 || v["activeRanges"].as_u64().unwrap_or(0) >= 4)
}

async fn work_one(s: &AppState) -> Result<Option<u64>> {
    let row = sqlx::query("SELECT j.id AS job,j.attempts,j.next_attempt,s.id,s.bytes,s.sha256,a.version FROM source_jobs j
        JOIN samples s ON s.id=j.payload JOIN packs p ON p.id=s.pack_id JOIN asset_registry a ON a.id=s.id
        WHERE j.kind='waveform-v3' AND j.state IN ('queued','retry') AND j.next_attempt<=$1
        AND j.id='waveform-v3:' || s.id || ':' || a.version AND s.status='published' AND p.status='published'
        ORDER BY j.next_attempt,j.id LIMIT 1").bind(crate::routes::now()).fetch_optional(&s.db).await?;
    let Some(row) = row else { return Ok(None); };
    if row.get::<i64,_>("next_attempt") >= 0 && busy_playback(s).await { return Ok(None); }
    let id = row.get::<String,_>("id");
    let job = row.get::<String,_>("job");
    let version = row.get::<String,_>("version");
    let bytes = row.get::<i64,_>("bytes").max(0) as u64;
    let claimed = sqlx::query("UPDATE source_jobs SET state='running' WHERE id=$1 AND state IN ('queued','retry')")
        .bind(&job).execute(&s.db).await?.rows_affected();
    if claimed == 0 { return Ok(None); }
    let mut fetched = 0;
    let outcome = async {
        let digest:String=row.get("sha256");
        let key=if r9_cloud_library::cloud::valid_sha(&digest) {
            format!("pcm-minmax-v3:{bytes}:{digest}")
        } else {
            format!("source-pcm-minmax-v3:{id}:{version}")
        };
        let cached = sqlx::query("SELECT d.overview,d.detail,d.frames,d.lanes,w.rate,w.channels
            FROM waveform_details d JOIN waveform_peak_cache w ON w.content_key=d.content_key WHERE d.content_key=$1")
            .bind(&key).fetch_optional(&s.db).await?;
        let waveform = if let Some(row) = cached {
            Waveform { overview: STANDARD.decode(row.get::<String,_>("overview"))?,
                detail: STANDARD.decode(row.get::<String,_>("detail"))?,
                frames: row.get::<i64,_>("frames") as u64, rate: row.get::<i64,_>("rate") as u32,
                channels: row.get::<i64,_>("channels") as u16, lanes: row.get::<i64,_>("lanes") as usize }
        } else {
            fetched = bytes;
            let waveform = s.sources.measure_waveform(s, &id).await?;
            let mut tx = s.db.begin().await?;
            sqlx::query("INSERT INTO waveform_peak_cache(content_key,peaks,duration,coverage,rate,channels)
                VALUES($1,$2,$3,$3,$4,$5) ON CONFLICT(content_key) DO NOTHING")
                .bind(&key).bind(STANDARD.encode(waveform.legacy())).bind(waveform.duration())
                .bind(i64::from(waveform.rate)).bind(i64::from(waveform.channels)).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO waveform_details(content_key,frames,bins,lanes,overview,detail)
                VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT(content_key) DO NOTHING")
                .bind(&key).bind(waveform.frames as i64).bind((waveform.detail.len() / (2 * waveform.lanes)) as i64)
                .bind(waveform.lanes as i64).bind(STANDARD.encode(&waveform.overview)).bind(STANDARD.encode(&waveform.detail))
                .execute(&mut *tx).await?;
            tx.commit().await?;
            waveform
        };
        persist(s,&id,&version,&key,&waveform).await
    }.await;
    match outcome {
        Ok(()) => {
            sqlx::query("UPDATE source_jobs SET state='complete',error='' WHERE id=$1").bind(&job).execute(&s.db).await?;
        }
        Err(error) => {
            let attempts = row.get::<i64,_>("attempts");
            let auth = error.is::<crate::sources::DriveReauthRequired>();
            let state = if !auth && attempts >= 7 { "failed" } else { "retry" };
            sqlx::query("UPDATE source_jobs SET state=$1,attempts=$2,next_attempt=$3,error=$4 WHERE id=$5")
                .bind(state).bind(attempts + i64::from(!auth))
                .bind(crate::routes::now() + (30_000_i64 << attempts.min(6)))
                .bind(if auth { "Reconnect Google Drive" } else { "Waveform source could not be read" })
                .bind(&job).execute(&s.db).await?;
            tracing::warn!(%error, "Waveform job deferred");
        }
    }
    Ok(Some(fetched))
}

pub async fn run(s: AppState) -> Result<()> {
    ensure!(crate::production::enabled(&s), "Waveform worker requires a production catalog");
    let lock = std::fs::OpenOptions::new().write(true).create(true).truncate(false)
        .open(s.config.cloud_data_dir.join("waveform-worker.lock"))?;
    fs2::FileExt::try_lock_exclusive(&lock)?;
    sqlx::query("UPDATE source_jobs SET state='queued' WHERE kind='waveform-v3' AND state='running'").execute(&s.db).await?;
    crate::reanalysis::report("sounds", crate::reanalysis::audio(&s).await);
    tokio::try_join!(backfill_loop(&s), work_loop(&s), work_loop(&s), work_loop(&s))?;
    Ok(())
}

async fn backfill_loop(s: &AppState) -> Result<()> {
    loop {
        if crate::connections::connected(&s.config) && !crate::connections::rejected(&s.config)? {
            // A busy database must not end the worker: try again next round.
            if let Err(error) = backfill(s).await {
                tracing::warn!(%error, "Waveform backfill deferred");
            }
        }
        tokio::time::sleep(Duration::from_secs(20)).await;
    }
}

async fn work_loop(s: &AppState) -> Result<()> {
    loop {
        if !crate::connections::connected(&s.config) || crate::connections::rejected(&s.config)? {
            tokio::time::sleep(Duration::from_secs(5)).await;
            continue;
        }
        let start = std::time::Instant::now();
        let worked = match work_one(s).await {
            Ok(worked) => worked,
            Err(error) => {
                tracing::warn!(%error, "Waveform worker paused");
                tokio::time::sleep(Duration::from_secs(10)).await;
                continue;
            }
        };
        match worked {
            Some(bytes) => {
                let wait = Duration::from_secs_f64(bytes as f64 / 1_048_576.).saturating_sub(start.elapsed());
                let deadline = tokio::time::Instant::now() + wait;
                while tokio::time::Instant::now() < deadline {
                    let urgent: Option<i64> = sqlx::query_scalar("SELECT CAST(1 AS BIGINT) FROM source_jobs WHERE kind='waveform-v3' AND state='queued' AND next_attempt < -1000000000000 LIMIT 1")
                        .fetch_optional(&s.db).await.unwrap_or(None);
                    if urgent.is_some() { break; }
                    tokio::time::sleep(deadline.saturating_duration_since(tokio::time::Instant::now()).min(Duration::from_millis(250))).await;
                }
            },
            None => tokio::time::sleep(Duration::from_millis(400)).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// R9_WAVS=a.wav:b.wav cargo test -p r9-cloud-server --lib waveforms::tests::real_wavs -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_wavs_measure() {
        for path in std::env::var("R9_WAVS").expect("R9_WAVS").split(':') {
            let result = PacketDecoder::new(Box::new(std::fs::File::open(path).unwrap()), "wav").and_then(measure);
            eprintln!("{path}: {:?}", result.as_ref().map(|w| (w.frames, w.rate, w.channels)).map_err(|e| format!("{e:#}")));
            result.unwrap();
        }
    }

    #[test]
    #[ignore = "requires ffmpeg on the test host"]
    fn waveform_matches_ffmpeg_reference_pcm() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("reference.wav");
        let mut samples = vec![0.0f32; 48_000];
        for i in 300..3900 {
            let signal = (i as f32 * 0.13).sin() * 0.035;
            samples[2*i] = signal;
            samples[2*i+1] = -signal;
        }
        samples[26_121] = 0.93;
        samples[46_200] = -0.65;
        r9_cloud_library::audio::write_wav(&path, &Audio { samples, channels: 2, sample_rate: 48_000 }).unwrap();
        let output = std::process::Command::new("ffmpeg").args(["-v", "error", "-i"])
            .arg(&path).args(["-f", "f32le", "-acodec", "pcm_f32le", "pipe:1"]).output().unwrap();
        assert!(output.status.success(), "FFmpeg fixture decode failed");
        let reference: Vec<f32> = output.stdout.chunks_exact(4).map(|bytes| f32::from_le_bytes(bytes.try_into().unwrap())).collect();
        let wave = measure(PacketDecoder::new(Box::new(std::fs::File::open(path).unwrap()), "wav").unwrap()).unwrap();
        assert_eq!(wave.frames as usize * 2, reference.len());
        let bins = wave.detail.len() / 4;
        let frames = wave.frames as usize;
        for (index, bin) in wave.detail.chunks_exact(4).enumerate() {
            let first = (index * frames).div_ceil(bins);
            let end = ((index+1) * frames).div_ceil(bins);
            for channel in 0..2 {
                let (low, high) = (first..end).map(|i| reference[2*i+channel])
                    .fold((f32::INFINITY, f32::NEG_INFINITY), |(low,high),v| (low.min(v),high.max(v)));
                let decode = |v| peak_magnitude(v).copysign(f32::from(v as i8));
                assert!((decode(bin[2*channel]) - low).abs() <= 0.01);
                assert!((decode(bin[2*channel+1]) - high).abs() <= 0.01);
            }
        }
    }

    #[test]
    fn stereo_peaks_preserve_polarity_and_exact_pcm_frame_buckets() {
        let mut peaks = Peaks::new(Some(2048), 2);
        let mut samples = vec![0.;4096];
        samples[2000] = -0.25;
        samples[2001] = 0.8;
        peaks.add(&Audio { samples, sample_rate: 48000, channels: 2 }).unwrap();
        let detail = peaks.finish(BINS);
        assert_eq!(detail.len(), BINS * 4);
        assert_eq!(detail[499*4..500*4], [0;4]);
        let peak = &detail[500*4..501*4];
        assert!((peak[0] as i8)<0 && peak[1] == 0 && peak[2] == 0 && (peak[3] as i8)>0);
        assert!((peak_magnitude(peak[0]) - 0.25).abs()<0.01);
        assert!((peak_magnitude(peak[3]) - 0.8).abs()<0.01);
    }
}
