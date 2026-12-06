# R9-CLOUD Admin Center → Admin Web: Migration Plan

สถานะ: อนุมัติแล้ว 2026-12-05 (Lloyd) · branch `worktree-admin-web`

## 1. ทำไม

Admin ทั้งหมดอยู่ใน Owner console ของ desktop (`src/pages/admin/OwnerPage.tsx` และแท็บย่อย 11 แท็บ) ซึ่งมีข้อจำกัดดังนี้

- **ใช้ได้แค่ใน desktop:** ทุก request ผ่าน Tauri `remote_request` (`src-tauri/src/remote.rs:210`) ที่รับแค่ GET/POST/PUT/PATCH
- **ไม่มี realtime:** ใช้ polling ทุก 2.5–30 วินาที และตอนบูต prefetch admin GET อีก 9 ตัว (`src/launch/useBootTasks.ts`)
- **มี role เดียว:** มีแค่ Owner (`OWNER_USER_ID`; extractor `Owner` ใน `crates/server/src/auth.rs`)
- **เบราว์เซอร์ล็อกอินไม่ได้:** login รับแค่ redirect แบบ loopback ของ desktop

Admin Web แยกงาน administration ออกจาก desktop ใช้ Core API และ Postgres เดิมเป็น single source of truth และ deploy แยกได้

## 2. ผล Audit

### KEEP

| ระบบ | ที่อยู่ |
|---|---|
| Core API (axum 0.8) + hardening (rate limit, headers, body timeout) | `crates/server/src/lib.rs`, `hardening.rs` |
| Postgres + sqlx Any (รองรับ SQLite ด้วยสำหรับ dev/test) | `crates/server/migrations/*` |
| Google OIDC + PKCE, JWT HS256 อายุ 300 วินาที + refresh แบบหมุนเวียน 30 วัน | `vps_auth.rs` |
| SSE `/v1/events` ของ catalog สำหรับ desktop | `sources.rs` |
| ZIP safety: entries, ratio, symlink, path | `crates/library/src/archive.rs` |
| SSRF guard ของ remote import | `sampledrive.rs` (`safe_url`, `public_ip`) |
| R2 presign (GET/PUT/HEAD/DELETE, TTL สั้น) | `storage.rs` |
| Job queue `source_jobs` + leases + backoff | `sources.rs`, `derive.rs`, `catalog_audio.rs`, `waveforms.rs` |
| Tauri updater + minisign + `latest.json` บน releases repo | `src-tauri/tauri.conf.json`, `.github/workflows/release.yml` |
| r9-deploy (health check + rollback อัตโนมัติ) | `deploy/r9-deploy.sh` |
| Backup (restic + timer) | `deploy/backup-production.sh` |

### MIGRATE (Owner console → Admin Web)

| แท็บเดิม | Module ใหม่ |
|---|---|
| Overview (3 ตัวเลข) | Overview Dashboard |
| Sources, SourceImportProgress, DriveBrowser, ArchiveInspector, AdminAutomation (Drive) | Sources & Imports |
| PackManagement, PackOrganizer (merge), CoverSearch, Categories, Artists | Packs |
| AdminCatalog + MetadataEditor | Library |
| SampleDrive | Sources & Imports → SampleDrive |
| MediaDashboard + InstantPreviews | Jobs + Monitoring |
| Customers | Users |
| Audit | Audit Logs |

### MERGE

- **Cover:** ตอนนี้ตั้งได้ 3 ที่ (CoverSearch, MetadataEditor, pack scope ใน Catalog) รวมเป็น Cover picker เดียวที่ใช้ทั้งระดับ pack และ asset
- **Categories / pack-management:** แต่ละแท็บโหลดซ้ำกัน ให้ใช้ TanStack Query key ร่วมกัน
- **สถานะ worker 6 endpoint** (`media-worker`, `derive`, `waveforms`, `import-worker`, `full-stream`, `taxonomy`) อยู่ใต้หน้า Jobs/Monitoring เดียว และอัปเดตด้วย heartbeat + event แทน polling

### REFACTOR

- **Admin route:** `Owner` เปลี่ยนเป็น `Staff<Perm>` (Owner ยังผ่านทุกสิทธิ์ desktop จึงไม่กระทบ)
- **Audit:**
  - write ที่ไม่มี audit (`media-worker` retry, `derive/retry`, cover-search jobs ฯลฯ) ต้องเขียน audit
  - `GET /v1/admin/audit` ได้ filter + cursor + export
  - audit log เป็น append-only
- **CORS:** เพิ่ม `DELETE` (endpoint `DELETE /v1/admin/artists/{slug}` มีอยู่แล้ว แต่ CORS ไม่อนุญาต)
- **Login:** เพิ่ม redirect สำหรับ admin web แบบ exact match จาก env `ADMIN_WEB_CALLBACK_URL` (flow ของ desktop เหมือนเดิม)
- **`login_sessions`:** เก็บ `client_kind`, `user_agent`, `last_seen_at` เพื่อดู device/session และใช้ force logout

### REMOVE (หลัง cutover ที่ Lloyd อนุมัติแล้วเท่านั้น)

- `src/pages/admin/*` (Owner console ทั้งชุด) รวมถึงเมนูใน sidebar, command palette และ prefetch ใน `useBootTasks`
- admin fixtures ใน `src/preview/bridge.ts` (mock ของ dev preview), test ของ `archive-jobs` ที่เลิกใช้แล้ว
- **ไม่ลบ** `/v1/admin/*` เพราะ desktop รุ่นที่ผู้ใช้ยังไม่อัปเดตยังเรียกอยู่

### DEFER / ปิดด้วย flag

| ระบบ | เหตุผล |
|---|---|
| Plugin host / audio workers / plugin sessions | ไม่มี runtime ใน repo จึงทำแค่ catalog (CRUD จริง) ส่วนที่เหลือปิดด้วย flag `plugin_host` |
| Billing UI | โค้ด Stripe ยอมรับแค่ `sk_test_`; module นี้แสดงเฉพาะเมื่อ `ENABLE_BILLING=true` |
| Coupons, License management | ไม่มี business requirement |
| Geographic analytics | ใช้แค่ `CF-IPCountry` (ไม่เก็บ IP) และเริ่มนับตั้งแต่วันที่ deploy |

### บั๊กที่พบระหว่าง audit

- Artist delete ใน desktop เสีย: `remote.rs:216` ปฏิเสธ DELETE และ CORS ก็ไม่อนุญาต
- `R9-ICON.png` ไม่มีที่ไหนใช้งาน
- ข้อความ UI ขัดกันเอง: "ตรวจไฟล์ใหม่ทุก 15 วินาที" กับ "Drive ทุก 30 วินาที"

## 3. สถาปัตยกรรมเป้าหมาย (ย่อ ดูรายละเอียดใน ADMIN_ARCHITECTURE.md)

```
Browser ─HTTPS─> Cloudflare tunnel ─> admin (Next.js, 127.0.0.1:58799)
                                         │  HttpOnly session cookie (encrypted)
                                         │  server-side fetch, Bearer
                                         ▼
                                       api (axum, compose network) ─> Postgres
                                         ▲
             desktop (Tauri) ─HTTPS──────┘  (เหมือนเดิม)
```

## 4. ลำดับ phase, dependency และ rollback

| Phase | ผลกระทบ | Rollback |
|---|---|---|
| 1 RBAC + web login + audit | server: migration 017 (additive) และเปลี่ยน extractor ของ route | redeploy image ก่อนหน้า (r9-deploy rollback อัตโนมัติ); ตารางใหม่ไม่มีโค้ดเก่าเรียก จึงทิ้งไว้ได้ |
| 2 Realtime + monitoring | migration 018, heartbeat ทุก worker, SSE ใหม่ | เหมือนข้างบน; `admin_events` ถูก prune เองภายใน 7 วัน |
| 3 Module backend | migration 019, endpoint ใหม่ | เหมือนข้างบน |
| 4–7 Admin Web | container ใหม่ ไม่กระทบ desktop/API | `docker compose stop admin` หรือ rollback tag ของ image admin |
| 8 Deploy | service `admin`, ingress `admin.r9clubradio.com` | ลบ ingress rule แล้วหยุด service |
| 10 Cutover | ถอด Owner console ออกจาก desktop | release desktop รุ่นก่อนหน้ายังใช้ endpoint เดิมได้ |

### Migration บน production

production ใช้ `SAMPLEVAULT_EXISTING_SCHEMA=1` จึงต้อง apply schema เอง และต้องทำ**ก่อน** deploy server รุ่นใหม่ (server รุ่นใหม่ตรวจ schema 017–019 ตอน start ถ้าไม่ครบจะไม่ start และ r9-deploy จะ rollback ให้)

```
sudo docker exec -i samplevault-owner-postgres-1 \
  psql -v ON_ERROR_STOP=1 -U samplevault_app -d samplevault < deploy/admin-postgres.sql
```

- **ที่มาของไฟล์:** สร้างจาก `samplevault-server --admin-postgres-sql` และมี test ตรวจว่าตรงกับ generator และไม่มีคำสั่งทำลายข้อมูล
- **ไม่ต้อง GRANT:** `samplevault_app` เป็นเจ้าของ schema อยู่แล้ว
- **ปลอดภัยที่จะรันซ้ำ:** CI รันสองรอบบน Postgres 16 ทุก PR

ขั้นตอนเต็ม (snapshot ก่อน, ตรวจหลัง apply, rollback) อยู่ใน ADMIN_DEPLOYMENT.md และทุกครั้งต้องให้ Lloyd อนุมัติก่อน

## 5. จุดที่ต้องขออนุมัติ

1. Apply migration บน production
2. ติดตั้ง `r9-deploy` ฉบับใหม่, เพิ่ม tunnel ingress, เพิ่ม env ใหม่บน VPS
3. Cutover: ถอด Owner console ออกจาก desktop
4. การลบข้อมูลจริง (เช่น orphan cleanup บน production bucket)

## 6. Feature parity checklist (ใช้ตอน cutover)

- [ ] Sources: add / pause / resume / rescan / primary / remove / zip-mode
- [ ] Drive connection + folder picker + client credentials
- [ ] Import progress + import worker status
- [ ] Archive inspector + retry
- [ ] Packs: delete / hide / publish / restore, metadata, merge, covers, cover search
- [ ] Catalog: search, metadata edit, bulk edit, cover candidates
- [ ] Categories create
- [ ] Artists upsert / images / delete
- [ ] SampleDrive: sync / import-json / import / retry / cancel / export
- [ ] Media / derive / waveforms / full-stream status + retry
- [ ] Users status (active / pending / suspended)
- [ ] Audit view
