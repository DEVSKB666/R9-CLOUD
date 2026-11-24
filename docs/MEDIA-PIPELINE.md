# Remote media pipeline

API and worker are separate processes on the service host. They share the catalog volume and PostgreSQL. End-user apps receive bounded previews, metadata, thumbnails and waveform peaks. Originals remain on Drive; previewing never pins an original. Explicit preparation downloads verified originals into the existing permanent DAW vault.

`MEDIA_WORKER_MODE=external` stops the API audio worker; run `samplevault-server --worker` with the same environment, `CLOUD_DATA_DIR` and shared volume. Preview workers claim jobs with DB leases and heartbeat. Two tasks are allowed; one slot is reserved for clicked previews and the other processes backfill or clicked jobs. Cached derivatives are content-hashed, version-bound WAVs in the private `samplevault-previews` bucket. The API checks publication before issuing a 120-second URL for a matching derivative in private Supabase Storage. The native client accepts only its configured Storage origin and the preview bucket path. API media URLs remain the fallback. The API reads cached objects; it does not decode in external mode. Cache misses wait up to 12 seconds for the worker and return HTTP 503 / PREVIEW_PENDING afterwards. Previews retain the existing bounded 12-second mono/16k format. Cold-start performance depends on ZIP compression and the network.

The taxonomy worker assigns genre/instrument/type/sound facets with name/path evidence and existing acoustic BPM/key analysis. It never invents an acoustic genre prediction. Manual metadata overrides win. Public category lists hide zero-count nodes; Owner reconciliation merges equivalent names within a parent and prunes unreferenced leaves. Existing sample IDs and DAW files are retained.

## Splice observations

Used the reverse-engineer-anything skill against `/Applications/Splice.app/Contents/Resources/app`. The initial whole-app static analysis hit its provider per-source deadline. A narrowed REA analysis of shipped `desktop-main/623.1ff342ae15af7b5f.js` and `desktop-main/515.9f501e75889918fb.js` succeeded (retained parent Evidence `ev_29c2c61e3d5550bc4ee85fab1ccb1a7cf9308e6e8a1c525be96f1b09953b66f7`). Coverage is partial and static, not a runtime/network trace.

Additional direct static inspection of the shipped main bundle showed metadata fields for tags (uuid/label), BPM, key, asset category, localInfo.path and cover file types. The row obtains a waveform via waveformService and a waveform file URL. Preview loading uses a separate preview URL and decoded audio buffer with a reused promise. These observations motivate separation of waveform metadata, preview media and verified local originals; they do not establish Splice's server-side classification algorithms. No proprietary implementation was copied.

References: https://github.com/bbc/audiowaveform and https://github.com/bbc/waveform-data.js document precomputed peaks. The existing Rust/Symphonia decoder is retained instead of adding another analysis executable or browser audio decoding dependency.

## Deployment

`deploy/compose.yaml` uses the unique project name `samplevault`, private volume `samplevault_catalog`, host loopback port 58787, API CPU limit 1 / RAM 1 GiB, worker CPU limit 2 / RAM 2 GiB. It does not configure an existing site's proxy or ports 80/443. `SAMPLEVAULT_ENV_FILE` selects a private environment file. Build in a separately resource-limited container or use the provided Dockerfile. Never copy `.env`, secrets, catalogs or customer originals into a container image.

The deployed private instance uses a dedicated macOS LaunchAgent `studio.samplevault.tunnel` to forward local API port 8787 to VPS loopback 58787. Its SSH key is restricted to that destination and cannot start shell commands. If the route becomes unresponsive, `launchctl kickstart -k gui/$(id -u)/studio.samplevault.tunnel` reconnects only this tunnel. The launch agent reconnects on process exit and uses SSH keepalives. The native API URL stays unchanged. No desktop release bundle was built.
