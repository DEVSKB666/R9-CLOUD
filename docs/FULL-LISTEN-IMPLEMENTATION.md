# Full original listening — implementation work log

## Contract

User selected **cloud.r9clubradio.com**. Do not change `media.r9clubradio.com`: DNS inspection showed it is attached to the existing public R2 bucket `r9club-public-media`. That public bucket is not suitable for private audio caching. Use a separate private `samplevault-media-cache` bucket.

Full playback is an active-account capability, separate from license/DAW download. Encoded original bytes stay in bounded RAM on desktop; no preview/download-original call is used for cloud listening. Only explicit DAW preparation persists originals. No audio bytes go in PostgreSQL/SQLite.

## Implemented

- `/v1/playback-grants`: JWT-only listener extractor, single active/published/version query, 120-second sealed capability, grant throttling, exact cloud hostname.
- Separate `--media` process (`8788`, mapped only to VPS loopback `58788`): strict single Range / HEAD, source range validation, publication/account checks cached up to 30 seconds per user/asset/version; each grant freshly checks policy, metadata cache, global/per-user/per-asset limits and bounded waiting, Drive throttle cooldown.
- Media process has no request URL tracing; internal metrics use a short-lived encrypted header capability. Owner status proxies only the allowed private service origin.
- Stored ZIP: validate local header and proxy original member ranges. Deflate: only selected member, verified size/CRC, private temporary directory with 4 GiB aggregate quota / 2 GiB member limit; cross-process file locking for prepare/active reads. Never expands whole pack.
- R2 requested-range cache: private-verification gate, version/range keys, 10 GiB exact cap, persisted reservations before object PUT, LRU/active leases, single-flight followers, startup reservation cleanup, one coordinator per shared volume, bounded manifest. Connected to the dedicated private R2 cache.
- PacketDecoder in library; ListenSource on desktop uses 64 KiB initial reads then <=1 MiB, validates origin/ranges/version on renewal, supports seek/cancellation, no file APIs.
- Native StreamingPlayer: producer demux/decode outside CPAL callback; fixed 10-second atomic PCM ring; buffering/pause/seek/stop/EOF/loop; uses existing device configuration. Callback has no network/locks/allocation. Basic linear output resampling currently remains; source encoded data is unchanged.
- Cloud play and legacy play_sample cloud path use streaming. warm_preview is a compatibility no-op; automatic startup demo audio creation removed. UI shows buffering and batches catalog refresh events.
- New DAW preparations preserve exact original basename and extension, with sample identity in internal directories; previous DAW files are not moved. Render cache key changed to v2.

## Deployed infrastructure — 2026-11-13

- Tunnel `samplevault-listen` (`198a14e8-8195-4ef2-8feb-97b1ae596629`) routes **cloud.r9clubradio.com → http://media:8788**. Public HTTPS health returns `full-listen-v2`.
- Private `samplevault-media-cache` bucket created; Cloudflare Public Access observed **Disabled**. Dedicated Object Read & Write credential is scoped only to this bucket and source IPv4 `135.148.32.170`. Existing public bucket/token unchanged.
- R2 verified from VPS over IPv4: PUT, first/middle/end exact206, HEAD, unauthenticated access denied, disposable object DELETE. Separate R2_CACHE_ACCESS_KEY_ID/R2_CACHE_SECRET_ACCESS_KEY avoid changing derivative storage credentials.
- API + media enabled and running image binary SHA256 **a8f95ccdcf62a6e7bb10a77023baef78ce03d36a23984a083ec8bde3e5502c33**. Both container hashes matched the compiled artifact. Media has a separate startup path that validates existing tables without schema migrations/import-job mutation. API batches PostgreSQL security DDL, distinguishes missing columns from connection failures and retries initialization.
- Worker and unrelated 9router/Umami/Umami DB were not restarted. No ports80/443 or reverse proxy changes. API remains loopback58787; media loopback58788, reached publicly only through Tunnel.
- Rollback image `samplevault-server:rollback-full-listen-20261113` and previous runtime binary retained. Operations environment: `/home/ubuntu/samplevault/config/full-stream.compose.env`; activate using `/home/ubuntu/samplevault/config/activate-full-stream.sh`. Private credentials remain only in protected config/token files, not source.
- Official connector digest: `cloudflare/cloudflared@sha256:b94b96edf2c9c4360f8879c8580cfaa99077f19c849ec595ca2f711b27d4f344`, UID10001, mode0400 token. Media/API resource caps remain1CPU/1GiB each.

## Verified behavior

- Final full workspace passed: server79, native19, library suites; opt-in live discovery/PostgreSQL/native playback/codec tests are separately gated. TypeScript and UI36 passed. After the IPC permission fix, native19 passed again. See `artifacts/full-listen-validation-20261113.json` for measured evidence.
- Codec matrix with disposable30-second source fixtures: 24-bit WAV, AIFF, FLAC, MP3 CBR/VBR with ID3, full packet decode and seek all passed. Largest fixture decoded packet9216 floats; no whole-track allocation.
- Real native CPAL test using a disposable active listener with **no wallet/license**: original MP3 duration245.838s, consumed245.5s, pause/resume/seek, HEAD, first/middle/end ranges,416 all passed. Run took278.84s; capability renewal is exercised beyond its120-second lifetime. Output was muted intentionally. Source bytes decoded progressively into bounded RAM; audio-file snapshots of desktop data and vault were identical before/after.
- Original format/encoded bytes remain unchanged in transport. Output uses current hardware configuration with basic linear resampling where needed; this is not a measured claim of bit-perfect output at differing device sample rates.
- Observed first-audio times: initial cold14.69s, warm4.43s, after media restart6.87s. Zero underruns in these runs. Streaming test process observed24–31MiB RSS; these numbers exclude the React desktop UI. No claim of Splice-equivalent latency.
- Ten **distinct real active accounts** requested the same64KiB original range concurrently through public HTTPS: all206, identical SHA256, no retries; TTFB1.13–3.369s. This tests concurrent HTTP ranges, not ten continuous full-track CPAL players. Disposable accounts removed after each run; no emails sent and no existing accounts modified.
- Real authorization: anonymous grant401; active/no-wallet grant200; pending account403; forged and wrong-sample capabilities403. Expired/wrong-version, ignored provider Range and ZIP stored/deflate cases passed local integration tests.
- Private R2 manifest observed ready encoded range objects after real playback. Mock HTTP tests verify fill→ten single-flight followers→hit, version miss and corruption rejection. Unit tests cover exact10GiB limit, LRU, active leases and reservations. Filling a real bucket to10GiB was deliberately not performed.
- Exact Unicode/case/extension DAW basenames, same-name/different-content isolation and existing vault persistence passed library tests. **Actual OS drag into FL/Ableton remains unverified.**

## Desktop session boundary and remaining verification

macOS Keychain lookup for the user's session blocks pending OS permission. CUA explicitly refuses SecurityAgent access for safety. User has been asked to unlock Keychain/allow SampleVault or sign in again; no password requested in chat. A test-only private session injection was used for the disposable listener; it is compiled only under `cfg(test)` and is absent from the desktop application.

Normal session lookup now runs on a blocking worker with one outstanding lookup maximum and a10-second deadline; it reports an actionable unlock message instead of occupying network/runtime threads indefinitely. Desktop startup retires only known generated `preview_<valid-id>[.wav/.part]` cache files once; originals/vault/other files are preserved. Cloud warm-preview remains disabled.

Remaining: user-session playback after Keychain permission, actual FL/Ableton drag and exact OS basename, subjective listening/quality, continuous ten-client playback and broader network impairment/expiry/version-change measurements. Live Drive deflated MP3 and stored WAV passed native13-second playback, pause/resume/seek, HEAD/ranges/416 and no-desktop-audio-file checks. First audio14.13s/11.33s respectively, zero underruns; selected deflated member temp9,603,656 bytes on VPS with directory0700/file0600. Broader ZIP codec/full-duration coverage remains outstanding. Do not claim all end-to-end acceptance gates complete until these are observed. No desktop release/bundle/installer was built.

Legacy generated preview retirement removed81,521,348 bytes from this Mac; six cover WebP images remain. All disposable validation users were removed (database count0), and local/VPS credential import copies were deleted after private configuration verification.

The10GiB range-cache quota now reserves8MiB for the bounded manifest inside the limit; payload budget is10GiB minus8MiB. Focused cache HTTP/LRU/lease tests passed after this accounting adjustment.


## Startup latency changes — 2026-11-13

Listening grants use the dedicated HTTPS media origin, avoiding the catalog SSH tunnel. The media router exposes only health, authenticated grant creation, capability-scoped ranges and protected internal metrics; grant bodies are limited to 2 KiB. On media v1 only, native grant creation can fall back on HTTP404 to the existing API. Authentication errors never fall back.

Every grant freshly queries active account, published sample/pack and content version. First byte requests can reuse that exact policy snapshot, with a fixed30-second expiry that reads cannot extend. Revocation can therefore take up to30seconds. Verified source metadata is separately single-flight cached for at most30seconds and sealed into the short-lived capability. No raw Drive credentials or source IDs appear in grant JSON.

Native range fetching exposes validated response chunks to the background decoder before the entire requested range completes. Only one encoded page of at most1MiB is retained, separate from the10-second PCM ring. A local HTTP test waits for the decoder-side reader to consume the first chunk before sending the final chunk, proving progressive availability. Network and waits remain outside the CPAL callback.

MP3 grants can supply a validated numeric codecStart offset. The server inspects only leading ID3 headers, so the desktop skips embedded cover art/padding without downloading it. The native fallback performs the same header inspection for older servers. Audio-relative reads/seeks map to unchanged physical source bytes. Header parsing covers ID3v2.2/2.3/2.4 sizes, reserved flags, bounded chains and v2.4 footers. Symphonia0.5.5 ignores metadata limits in its ID3 reader, so explicit skipping is necessary; the supplied metadata limits alone are not a guaranteed allocation cap for all codecs.

Server startup warms public JWKS, Google credentials and the R2 manifest only. Desktop startup primes DNS/TLS using a bounded health response. Neither warmup reads source audio or writes listening audio to the desktop.

The updated API/media binary hashes match a8f95ccdcf62a6e7bb10a77023baef78ce03d36a23984a083ec8bde3e5502c33. The immediate predecessor is retained as samplevault-server:rollback-listen-pre-codecstart-20261113. Cold-after-restart native testing observed7273ms first audio,2700ms seek restart and1underrun; no desktop audio writes. This is a measured limitation, not a smoothness claim.

A real UI report exposed missing Tauri ACL registration for listen_full despite its registered handler. Added both AppManifest command and main-window allow-listen-full permission. Generated ACL now explicitly allows listen_full. A native regression test checks every registered handler across manifest and window capability, including module-qualified commands. Native dev app restarted with this fix; no release bundle was built.


Latest metadata-primed/cached-source native run: original MP3 duration245.838s,245.5s played,257.87s total test, first audio3107ms, seek restart2393ms,0underruns. Pause/resume/seek, HEAD, first/middle/end206 and416 passed. Desktop data/vault audio-file snapshots were unchanged. RSS sampled during this test ranged approximately10–35MiB, excluding desktop UI; this is observed RSS, not a measured peak. Range fetching continued beyond the capability's120-second lifetime. These measurements do not replace actual user-session listening or DAW drag verification.


Post-update real ZIP regressions also passed: deflated MP3 first audio3216ms/seek1651ms; stored WAV first audio4786ms/seek2699ms. Both played13seconds,0underruns, pause/resume/seek, HEAD/ranges/416 and unchanged desktop audio-file snapshots. Deflated-member temp use is server-side only; this test does not assert cold ZIP decompression speed.
