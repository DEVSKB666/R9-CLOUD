# R9-CLOUD Admin Web: สถาปัตยกรรม

## ภาพรวม

```
Browser ──HTTPS──> Cloudflare Tunnel ──> admin (Next.js 16, container :3000, host 127.0.0.1:58799)
                                           │  /api/*  = BFF (route handlers, Node runtime)
                                           │  cookie: sealed session (AES-256-GCM, HttpOnly, SameSite=Strict)
                                           │  server-side fetch + Bearer, compose network
                                           ▼
                                         api (axum, :8787) ──> PostgreSQL (samplevault)
                                           ▲          ▲
               desktop (Tauri) ──HTTPS─────┘          └── workers (media, import, derive, covers, waveforms…)
```

- **Core API (axum, `crates/server`)** เป็นแหล่งข้อมูลจริงที่เดียว และเป็นตัวตรวจสิทธิ์ (RBAC) ทุก request
- **Admin Web (`apps/admin-web`)** ไม่ต่อฐานข้อมูลตรง ไม่มี Docker socket และไม่มี shell ทุกอย่างผ่าน Core API บน network ภายในของ compose
- **desktop** ใช้ endpoint เดิมทุกตัว Owner ยังได้ทุกสิทธิ์ ระหว่างย้ายจึงใช้ได้ทั้ง Owner console เดิมและ Admin Web คู่กัน

## Backend ที่เพิ่ม (Rust)

| ส่วน | ไฟล์ | หน้าที่ |
|---|---|---|
| RBAC | `rbac.rs` | `Role` 5 ระดับ, `Perm` 16 ตัว, extractor `Staff<P>` / `AnyStaff`; สิทธิ์ที่เสี่ยงต้องมี `amr=mfa` |
| Admin core | `admin.rs` | `/me`, members, sessions, auth events, audit (filter + cursor + CSV), MFA (TOTP) |
| Web sign-in | `vps_auth.rs` | Google OIDC + PKCE รับ redirect `ADMIN_WEB_CALLBACK_URL` แบบตรงตัว, `client_kind=admin-web`, `auth_events` |
| Event store | `admin_events.rs` | trigger บน `audit_log` → `admin_events` (ลำดับด้วย `admin_event_clock`), SSE `/v1/admin/stream`, polling `/v1/admin/events` |
| Monitoring | `monitor.rs` | heartbeat ของทุก service, CPU/RAM/disk/net จาก `/proc` + `statvfs`, latency/error ring buffer → `metrics_minutely`, กฎแจ้งเตือน |
| Modules | `admin_modules.rs` | overview, accounts, jobs, library health, storage, analytics, settings/flags, notifications, backups, releases, plugins, subscriptions |

Migration ใหม่เป็นแบบ additive ทั้งหมด (`017_admin_rbac`, `018_admin_events`, `019_admin_modules`) ส่วน production ลงด้วย `deploy/admin-postgres.sql` ดู ADMIN_DEPLOYMENT.md

## Frontend (`apps/admin-web`)

```
src/
  app/
    (admin)/<module>/page.tsx   16 module + billing (client components, URL state)
    api/auth/{login,callback,logout,mfa/verify}   BFF sign-in
    api/core/[...path]           allowlisted proxy ไป Core (แนบ Bearer ฝั่ง server)
    api/realtime                 SSE passthrough (Last-Event-ID)
    api/session, api/health
    login/, layout.tsx, globals.css (design tokens)
  proxy.ts                       ไม่มี cookie → /login?next=
  components/  ui/ (button, field, badge, panel, overlay), shell/ (sidebar, topbar, palette, realtime signal),
               data-table (TanStack Table v9 + virtual), charts (Recharts), confirm, page, range
  lib/         api.ts (client fetch + CSRF), perms.ts, format.ts, mutate.ts, realtime/{sse,client,handlers}
               server/{env,seal,session,core,guard,with-session}  (server-only)
  providers/   QueryClient, MeGate, RealtimeBridge, theme
  features/types.ts              รูปร่าง response ของ Core
```

- **Stack:** Next.js 16 (App Router, `output: "standalone"`), React 19, TypeScript strict, Tailwind 4, Radix, TanStack Query/Table/Virtual, Recharts, react-hook-form + zod, cmdk, sonner, next-themes
- **State:** ข้อมูลจาก server อยู่ใน TanStack Query ส่วน filter, หน้า, แท็บ และ drawer เก็บใน URL (`useUrlState`) เพื่อให้ลิงก์แชร์ได้และกด back ได้
- **Permission ใน UI:** ซ่อนหรือปิดปุ่มตาม `me.permissions` (`can`, `canNow` สำหรับสิทธิ์ที่ต้องใช้ MFA) แต่ Core ตรวจซ้ำทุกครั้ง UI จึงไม่ใช่ด่านความปลอดภัย
- **Error:** แต่ละ widget แสดง skeleton, empty, error + retry และ 403/MFA แยกกันในตัวเอง มี `WidgetBoundary` กันไม่ให้ widget เดียวพังทั้งหน้า

## Design system

- **Token** ตามสเปก:
  - dark: `#09090B` / `#18181B` / `#27272A`, primary `#635BFF`
  - light: `#FAFAFA` / `#FFFFFF` / `#E4E4E7`
  - สถานะ: success / warning / destructive
- **ฟอนต์:** Geist + IBM Plex Sans Thai ตัวเลขใช้ `tabular-nums` (คลาส `.num`) ส่วน Geist Mono ใช้กับ ID เท่านั้น
- **รูปทรง:** ใช้เส้นขอบแทนเงา ไม่มี gradient ไม่มี glass มุมโค้ง 10 px สำหรับ panel และ 6 px สำหรับ control
- **ไม่มี emoji** มี e2e ตรวจทุกหน้า
- **กราฟ:** palette series ผ่าน dataviz validator ทั้ง light และ dark มีแกน y เดียวต่อกราฟ มี legend เมื่อมีตั้งแต่ 2 series และสลับดูเป็นตารางได้
- **จุดเด่น:** แถบระดับสัญญาณ realtime บน topbar แสดงสถานะการเชื่อมต่อและจังหวะ event
- **Responsive:** ทดสอบที่ 390 / 768 / 1024 / 1440 px ไม่มีหน้าไหนเลื่อนออกด้านข้าง

## Module ↔ แหล่งข้อมูล

| Route | Endpoint หลัก |
|---|---|
| `/` Overview | `overview`, `system`, `notifications` |
| `/users` | `accounts`, `accounts/{id}`, `accounts/bulk`, `users/{id}/status`, `users/{id}/logout-all`, `sessions/{id}/revoke` |
| `/library` | `assets`, `assets/{id}/metadata`, `assets/metadata`, `previews/lookup`, `library/issues`, `library/reindex`, `library/reanalyze` |
| `/packs` | `pack-management`, `packs/{id}/metadata`, `packs/{id}/cover`, `cover-search(+/jobs)`, `categories`, `artists` |
| `/sources` | `sources`, `sources/progress`, `sources/{root}/archives`, `drive/connection`, `drive/oauth/start`, `drive/disconnect`, `sampledrive*` |
| `/plugins` | `plugins` (ปิดด้วย flag `plugins`) |
| `/jobs` | `jobs`, `jobs/stats`, `jobs/{id}/{retry,cancel}`, `jobs/bulk` |
| `/monitoring` | `system`, `metrics/history` และ `metrics.updated` ทาง SSE |
| `/storage` | `storage`, `library/issues` |
| `/backups` | `backups`, `backups/restore-request` |
| `/releases` | `releases`, `releases/{id}` |
| `/analytics` | `analytics`, `analytics/export.csv` |
| `/audit` | `audit`, `audit/export.csv` |
| `/security` | `members`, `sessions`, `auth-events`, `mfa/*` |
| `/notifications` | `notifications`, `notifications/read` |
| `/settings` | `settings`, `settings/{key}` |
| `/billing` | `plans`, `orders`, `credits/adjust`, `subscriptions` (แสดงเฉพาะเมื่อ `ENABLE_BILLING=true`) |

## ข้อจำกัดที่ตั้งใจไว้

- **Plugin host / worker / session:** ไม่มี runtime ใน repo จึงทำแค่ catalog และเวอร์ชัน
- **CDN health และ orphan detection:** แสดงเป็น "ไม่ทราบ" หรือ "ไม่พร้อมใช้งาน" เพราะไม่มีข้อมูลจริงให้วัด ไม่ใส่ค่าที่เดาเอา
- **Analytics:** นับตั้งแต่วันที่ deploy (`usage_events`) ไม่มี backfill และไม่ประมาณค่าย้อนหลัง
- **การกู้คืน backup:** ทำบนเซิร์ฟเวอร์ตาม runbook เท่านั้น เว็บทำได้แค่บันทึกคำขอพร้อมเหตุผล
