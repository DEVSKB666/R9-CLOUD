# R9-CLOUD architecture

## Components

| Component | Where | Role |
|---|---|---|
| Desktop app (Tauri 2 + React) | macOS / Windows | Browse, instant preview from memory, drag to DAW |
| API (`samplevault-server`) | VPS, behind Cloudflare Tunnel → `samplevault-api.r9clubradio.com` | Auth (VPS Google sign-in), catalog, admin |
| Media (`--media`) | VPS → `cloud.r9clubradio.com` | Playback grants, original streaming fallback |
| Derive worker (`--derive-worker`) | VPS (own container, CPU/RAM-limited) | One-time lossless preview + waveform v4 per sound |
| Import worker (`--import-worker`) | VPS | Watches Google Drive, publishes new packs |
| Preview CDN | Cloudflare R2 `r9-previews` → `preview.r9clubradio.com` | Immutable lossless previews served from the edge |
| Originals | Google Drive | Source of truth; fetched once for derivation and for DAW export |
| Database | Postgres on VPS (internal network only) | Catalog, jobs, users |

## New pack flow

```
Google Drive folder
   │  (webhook / change feed)
   ▼
import worker ──► publish to catalog (visible in the app immediately)
                       │
                       ▼
                derive-v1 job (priority: opened/played > new pack > backfill)
                       │  fetch original once → decode once
                       ├─► lossless preview (FLAC, bit-identical PCM; compressed originals copied as-is)
                       ├─► waveform v4 (256 + 4096 bins, min/max/RMS, low/mid/high colour)
                       └─► loudness (EBU R128)
                       ▼
                R2 (content-addressed, immutable) ─► Cloudflare edge ─► app disk cache ─► RAM
```

* **Conversion happens once per sound.** A sound is re-derived only when its source file changes
  (new version). Identical audio (same PCM hash) shares one object.
* Until a sound is derived, the app streams the original (slower start) and the sound jumps to
  the front of the derive queue.

## Load and cost

* Playback traffic is served by Cloudflare's CDN and each user's disk cache, not by the VPS.
* The derive worker is network-bound (≈4% CPU in production). Guards:
  * container limits (`cpus: 2`, `mem_limit: 3g`), `DERIVE_CONCURRENCY` (default 3);
  * `DERIVE_MAX_MBPS` download budget (default 20 MB/s) so the shared uplink stays free;
  * pauses while listeners are active.
* Measured: ~0.62 MB per preview on average.

| Catalog | Preview storage | R2 cost / month |
|---|---|---|
| 21k sounds (Nov 2026) | ~13 GB | ~US$0.20 |
| 100k | ~62 GB | ~US$0.95 |
| 500k | ~310 GB | ~US$4.70 |

R2 has no egress fees.

## Derive worker: correctness and stability

* **Encoder:** the reference libFLAC encoder (`flac` CLI in the server image). It streams, so
  memory stays flat (≈30 MB for a typical loop). An earlier pure-Rust encoder (`flacenc`) used up
  to 1.5 GB on some 24-bit WAVs and produced non-identical output, replaced Nov 2026.
* **Bit-exact guarantee:** every FLAC preview is decoded back and its PCM hash compared with the
  original before upload; a mismatch fails the job, so a lossy or corrupt preview can never be
  published. Already-compressed originals (FLAC, MP3, …) are copied byte-for-byte. If `flac` is
  unavailable, the original bytes are used (still lossless).
* **Memory:** `DERIVE_MEMORY_MB` (default 1800) is a shared budget; each job reserves ~8× its
  original size. Decoding is capped at the file's declared length (+10%) and 10 min of audio.
* **One bad file can't stall the queue:** per-job timeout (180 s); errors retry with backoff and
  fail after 7 attempts with a short reason shown in the Owner console; a job that was running
  when the worker died 3 times is quarantined automatically on restart.
* **Scaling:** raise `DERIVE_CONCURRENCY`, or run another derive container on a second machine
  pointing at the same database, jobs are claimed atomically from `source_jobs`.
* **Diagnostics:** `docker compose run --rm derive --derive-sample <sample-id>` saves the
  original to `state/cloud/derive-debug/` and prints the derivation result.

## Deploys

1. Push to `main` → GitHub Actions **Server** workflow builds the image on GitHub's runners
   (no compilation on the VPS) and pushes `ghcr.io/devskb666/r9-cloud-server:<sha>`.
2. The **deploy** job (environment `production`, optional approval) runs
   `/usr/local/bin/r9-deploy <sha>` over a restricted SSH key: pull → restart → wait for
   container health + public `/health` → **automatic rollback** on failure.
3. Status: green/red check on the commit in GitHub; the Owner console → Media shows the server
   version and instant-preview progress.

## Operations

* Owner console → Media → **Instant previews**: ready %, queue, throughput, ETA, CDN storage,
  failures with one-click retry.
* Backups: `/var/backups/samplevault-*` (pg_dump + volumes); Cloudflare tunnel config rollback in
  `~/.r9-rollback/` on the owner's Mac.
