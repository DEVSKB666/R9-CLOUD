# R9-CLOUD Admin Web: Changelog

## 0.1.0: ย้าย Admin Center ออกจาก desktop (branch `worktree-admin-web`)

### Core API (`crates/server`)

- **RBAC** (`2810ad9`)
  - มี 5 role: Owner, Administrator, Content Manager, Support, Viewer และ 16 permission
  - ตาราง `admin_members`; Owner ยังมาจาก `OWNER_USER_ID`
  - endpoint `/v1/admin/*` เดิมทุกตัวเปลี่ยนจาก `Owner` เป็น `Staff<Perm>` แล้ว Owner ยังผ่านทุก endpoint
- **Sign-in ผ่านเว็บ:**
  - Google OIDC เดิมรับ redirect ที่ตรงกับ `ADMIN_WEB_CALLBACK_URL` เพิ่มจาก loopback ของ desktop
  - เก็บ `client_kind`, user agent, ip hash และ last seen ลงใน session
  - เพิ่มตาราง `auth_events`
- **Session:** ดูรายการ, revoke ทีละ session, logout-all
- **MFA (TOTP):** มี recovery code; `security.manage`, `releases.publish`, `backups.restore` ต้องยืนยัน MFA
- **Audit:**
  - ทุก write บันทึก before/after, เหตุผล และ ip hash
  - filter, cursor และ CSV export (กัน formula injection)
  - redact secret
  - Postgres ห้าม UPDATE และ DELETE
- **Realtime** (`616d6a0`):
  - `admin_events` ถูกเขียนโดย trigger บน `audit_log`
  - SSE `/v1/admin/stream` รองรับ `Last-Event-ID`, resync และกรองตาม role
  - polling สำรองที่ `/v1/admin/events`
- **Monitoring:**
  - heartbeat ของทุก service
  - host metrics จาก `/proc`
  - latency และ error rate เก็บลง `metrics_minutely`
  - กฎแจ้งเตือนส่งได้ทั้ง Discord และในแอป
- **Module APIs** (`126aeea`): overview, accounts (+bulk), jobs (retry/cancel/bulk, idempotent), library issues/reindex/reanalyze, storage, analytics (+CSV), settings และ feature flags, notifications, backups (`backup_runs`), releases (GitHub), plugins (catalog), subscriptions
- **`--admin-postgres-sql`** (`3976718`): สร้าง schema 017–019 แบบ additive สำหรับ production (`deploy/admin-postgres.sql`)

### Admin Web (`apps/admin-web`)

- **Foundation** (`42c89a1`):
  - Next.js 16 แบบ standalone
  - BFF sign-in ด้วย sealed cookie
  - CSRF แบบ double-submit + Origin
  - allowlisted proxy
  - realtime client (Web Lock + BroadcastChannel, backoff และ fallback เป็น polling)
  - design tokens dark/light, command palette
- **หน้าทั้ง 17** (`e3c87e9`, `5739af2`): Overview, Users, Library, Packs, Sources, Plugins, Jobs, Monitoring, Storage, Backups, Releases, Analytics, Audit, Security, Notifications, Settings และ Billing (เมื่อเปิด billing)
- **Layout:** ไม่มีหน้าไหนเลื่อนออกด้านข้างที่ 390, 768, 1024 และ 1440 px

### Deploy และ CI (`3976718`, `3d45e39`)

- **Dockerfile:**
  - รันเป็น non-root
  - มี healthcheck
  - CSP ของ media กำหนดตอน build
- **compose:**
  - service `admin` อยู่ใน profile ของตัวเอง
  - read-only และ `cap_drop: ALL`
- **`r9-deploy admin <sha>`:** มี health check และ rollback อัตโนมัติ ส่วน server deploy ไม่เปลี่ยน
- **`admin-web.yml`:** typecheck → lint → unit → build → Playwright e2e → GHCR → deploy (ปิดไว้จนกว่าจะตั้ง `ADMIN_WEB_DEPLOY=true`)
- **`ci.yml` job `admin-postgres`:**
  - ลง schema บน Postgres 16 จริงสองรอบ
  - ตรวจ trigger และการห้ามแก้ audit
  - รัน admin suites บน Postgres

## ผลทดสอบที่รันจริง (2026-12-06)

| ชุด | ผล |
|---|---|
| `cargo test` (library + server, SQLite) | ผ่าน 266 ไม่ผ่าน 0 (ignored 14: ชุดที่ต้องใช้ Postgres หรือ network) |
| admin suites บน PostgreSQL 16 (local, ก่อนเลิกใช้ Docker บน Mac) | `admin_tests` 10/10, `admin_module_tests` 10/10, `tests/postgres.rs` 1/1 |
| `admin-postgres.sql` บน Postgres 16 | apply สองรอบได้, probe ตอน start ผ่าน, UPDATE/DELETE บน audit ถูกปฏิเสธ |
| admin-web: tsc, eslint, vitest | ผ่าน, ผ่าน, ผ่าน 10/10 |
| `next build` | ผ่าน (ไม่ต้องใช้ secret ตอน build) |
| Playwright e2e (Core จริงบน SQLite + production build) | ผ่าน 9/9 |
| Docker image | build ผ่าน, healthy, uid 1000, ไม่มี auth ได้ 401, ไม่มี CSRF ได้ 403, SIGTERM ปิดใน 0.8 วินาที |

**ข้อจำกัดที่รู้อยู่:** `security_tests` ทั้ง suite ยังรันบน Postgres ไม่ได้ เพราะ assertion บางตัวใช้ SQL ของ SQLite โดยตรง (`printf` และ trigger syntax) จึงเปิดใช้ Postgres เฉพาะ `admin_*`

## สิ่งที่ยังไม่ได้ทำ หรือตั้งใจไม่ทำ

| เรื่อง | สถานะ | เหตุผล |
|---|---|---|
| ถอด Owner console ออกจาก desktop (cutover) | รออนุมัติ | ต้องผ่าน feature parity checklist ใน ADMIN_MIGRATION_PLAN.md ก่อน |
| Plugin host / worker / session | DEFER | ไม่มี runtime ใน repo; หน้า Plugins เป็น catalog จริง |
| ZIP upload จากเบราว์เซอร์ | DEFER | ใช้ import ผ่าน Sources/Drive/SampleDrive ที่มีอยู่ |
| การลบ orphan บน bucket | ไม่ทำในรุ่นนี้ | ต้องได้รับอนุมัติก่อนลบข้อมูลจริง |
| HMAC ระหว่าง BFF กับ Core (`ADMIN_INTERNAL_SECRET`) | ไม่จำเป็นตอนนี้ | admin เข้าได้ทาง tunnel อย่างเดียว ซึ่ง Cloudflare เขียน `CF-Connecting-IP` ทับให้แล้ว |
| Coupons และ licenses | DEFER | ยังไม่มี business requirement |
| CDN health, ประมาณค่า analytics ย้อนหลัง | ไม่ทำ | ไม่มีข้อมูลจริง จึงไม่แสดงตัวเลขที่ประมาณขึ้นมาเอง |

## ระบบที่ถอดออก (Cutover, branch `desktop-admin-cutover`)

ถอดออกจาก desktop:
- **หน้า Owner console ทั้งหมด** (`src/pages/admin/*` 19 ไฟล์ ประมาณ 2,700 บรรทัด)
- **การเข้าถึงหน้า admin:** page `admin` และ redirect
- **command palette:** คำสั่ง "Retry failed conversions" (ย้ายไปอยู่ในหน้า Jobs ของ Admin Web)
- **การ prefetch** `/v1/admin/*` ตอนเปิดแอป
- **preview fixture ของ admin** ใน `src/preview/bridge.ts`

แทนที่ด้วย:
- เมนู Owner ใน sidebar และคำสั่ง "Open Admin Web" ใน command palette
- เปิด `https://admin.r9clubradio.com` ผ่าน Tauri command `open_admin_web`
  - URL ตายตัว ไม่รับค่าจากหน้าเว็บ
  - ลงทะเบียนใน AppManifest และ capability แล้ว

ยังเก็บไว้:
- **endpoint `/v1/admin/*` เดิมทุกตัว:** desktop รุ่นก่อนหน้าที่ผู้ใช้ยังไม่อัปเดตยังเรียกใช้อยู่ และ Admin Web ใช้ร่วมด้วย
- **คำสั่ง `remote_request` ของ Tauri**
