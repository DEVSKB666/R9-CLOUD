# R9-CLOUD Admin API

ทุก endpoint อยู่ใน Core API (`crates/server`) ใต้ `/v1/admin/*` ใช้ `Authorization: Bearer <access token>`
เบราว์เซอร์ไม่ได้ถือ token เอง แต่เรียกผ่าน BFF `/api/core/<path>` ซึ่งแนบ token ให้ฝั่ง server (ดู ADMIN_SECURITY.md)

## Role และ permission

ที่มาคือ `crates/server/src/rbac.rs`:

| Permission | Owner | Administrator | Content Manager | Support | Viewer |
|---|:-:|:-:|:-:|:-:|:-:|
| `admin.read` | ✓ | ✓ | ✓ | ✓ | ✓ |
| `analytics.read` | ✓ | ✓ | ✓ | | ✓ |
| `users.read` / `users.write` | ✓ | ✓ | | ✓ | |
| `audit.read` | ✓ | ✓ | | ✓ | |
| `audit.export` | ✓ | ✓ | | | |
| `catalog.write`, `sources.manage`, `jobs.manage` | ✓ | ✓ | ✓ | | |
| `storage.manage`, `settings.write`, `notifications.manage`, `billing.manage` | ✓ | ✓ | | | |
| `security.manage`*, `releases.publish`* | ✓ | ✓ | | | |
| `backups.restore`* | ✓ | | | | |

- \* ต้องใช้ session ที่ยืนยัน MFA แล้ว (claim `amr = "mfa"`) ถ้ายังไม่ยืนยัน จะได้ `403 {"code":"mfa_required"}`
- **Owner:** คือ `OWNER_USER_ID` ใน env ไม่ได้มาจากตาราง ตั้งผ่าน API ไม่ได้
- **staff คนอื่น:** มาจากตาราง `admin_members`
- **บัญชีที่ถูกระงับ:** ถูกปฏิเสธทุก endpoint

## Response และ error

- **สำเร็จ:** ได้ JSON (camelCase)
- **ผิดพลาด:** ได้ `{"error": "<ข้อความ>", "code": "<code>"}`

| Status | ความหมาย |
|---|---|
| 401 | ไม่มี token หรือ token หมดอายุ |
| 403 | สิทธิ์ไม่พอ หรือ `mfa_required` |
| 404 | ไม่พบ |
| 409 | สถานะขัดกัน เช่น retry งานที่กำลังทำอยู่ |
| 422 | ข้อมูลไม่ผ่านการตรวจ (รวมถึงเหตุผลที่สั้นกว่า 8 ตัวอักษร) |
| 429 | rate limit |

- **การเขียนที่ต้องใส่เหตุผล:** ส่ง `reason` (อย่างน้อย 8 ตัวอักษร) เหตุผลจะถูกบันทึกลง audit
- **การเขียนที่เสี่ยงยิงซ้ำ:** ได้แก่ jobs, credits, bulk รองรับ header `Idempotency-Key` ถ้าส่ง key เดิมซ้ำจะได้ผลเดิมโดยไม่ทำงานซ้ำ

## Endpoint ใหม่ของ Admin Web

| Method | Path | Permission | หมายเหตุ |
|---|---|---|---|
| GET | `/me` | staff ทุก role | role, permissions, mfa, billingEnabled, flags |
| GET | `/overview` | admin.read | KPI ของช่วง `from`/`to` เทียบกับช่วงก่อนหน้า |
| GET | `/system` | admin.read | host metrics, DB latency, สถานะ service จาก heartbeat (stale > 30 วินาที = unknown, > 120 วินาที = offline) |
| GET | `/metrics/history` | admin.read | `metrics_minutely` ย้อนหลัง |
| GET | `/stream` | staff ทุก role | SSE (ดู ADMIN_REALTIME.md) |
| GET | `/events` | staff ทุก role | polling สำรอง `?after=<id>` |
| GET | `/accounts` | users.read | `q`, `status`, `staff`, `sort`, `offset`, `limit` |
| GET | `/accounts/{id}` | users.read | บัญชี, sessions, ประวัติ sign-in และกิจกรรม |
| POST | `/accounts/bulk` | users.write | `{ids, action: suspend\|activate\|logout, reason}` |
| POST | `/users/{id}/logout-all` | staff ทุก role* | revoke ทุก session ของผู้ใช้ |
| GET | `/sessions` | staff ทุก role* | `?user=` |
| POST | `/sessions/{id}/revoke` | staff ทุก role* | |
| GET | `/auth-events` | security.manage | cursor |
| GET | `/members` | security.manage | |
| PUT | `/members/{user}` | security.manage | `{role, reason}` กำหนด role `owner` ไม่ได้ |
| POST | `/members/{user}/remove` | security.manage | |
| POST | `/members/{user}/mfa-reset` | security.manage | |
| POST | `/mfa/setup` / `/mfa/verify` / `/mfa/disable` | staff ทุก role | TOTP; `verify` ออก token ใหม่ที่มี `amr=mfa` และให้ recovery codes |
| GET | `/audit` | audit.read | `actor`, `action`, `target`, `q`, `from`, `to`, `cursor` |
| GET | `/audit/export.csv` | audit.export | ใช้ filter ชุดเดียวกัน |
| GET | `/jobs` · `/jobs/stats` | admin.read | `kind`, `state`, `q`, cursor |
| POST | `/jobs/{id}/retry\|cancel` · `/jobs/bulk` | jobs.manage | idempotent |
| GET | `/library/issues` | admin.read | `?type=duplicate\|missing\|corrupt` |
| POST | `/library/reindex` | sources.manage | `{reason}` |
| POST | `/library/reanalyze` | jobs.manage | `{sampleIds, reason}` |
| GET | `/storage` | admin.read | bytes และจำนวนไฟล์จาก DB, quota ที่ตั้งเองใน settings |
| GET | `/analytics` · `/analytics/export.csv` | analytics.read | `from`, `to`, `compare` นับตั้งแต่วันที่ deploy |
| GET | `/settings` | admin.read | |
| PUT | `/settings/{key}` | settings.write (`packs.featured` ใช้ catalog.write) | ตรวจ schema ฝั่ง server ไม่มี secret หรือ env ในนี้ |
| GET | `/notifications` · POST `/notifications/read` | staff ทุก role | |
| POST | `/notifications` | notifications.manage | ประกาศถึงทีม |
| GET | `/backups` | admin.read | จาก `backup_runs` |
| POST | `/backups/restore-request` | backups.restore* | บันทึกคำขอลง audit เท่านั้น ไม่ได้สั่ง restore |
| GET | `/releases` | admin.read | sync จาก GitHub releases |
| POST | `/releases/{id}` | releases.publish* | publish/unpublish ต้องตั้ง `RELEASES_ADMIN_TOKEN` ไม่ตั้งจะเป็น read-only |
| GET | `/plugins` | admin.read | |
| PUT | `/plugins/{id}` · POST `/plugins/{id}/versions` | catalog.write | catalog เท่านั้น |
| GET | `/subscriptions` | billing.manage | |

\* `/sessions`, `/sessions/{id}/revoke` และ `/users/{id}/logout-all`:
- staff ทุก role ทำกับ session ของตัวเองได้
- ทำกับคนอื่นต้องมี `users.write`
- ทำกับ staff คนอื่นต้องมี `security.manage`

## Endpoint เดิมที่ย้ายมาใช้ RBAC

Owner console ของ desktop ใช้ endpoint ชุดเดิม Owner จึงยังผ่านทุก endpoint ส่วน role อื่นตรวจตามกฎนี้:

- **GET ทั้งหมด:** `admin.read`
- **`users/{id}/status`:** `users.write`
- **`credits/adjust`:** `billing.manage`
- **`sources*`, `drive/*`, `sampledrive*`, `archive-jobs`:** `sources.manage`
- **`assets/*/metadata`, `packs/*`, `pack-management/*`, `categories`, `artists/*`, `cover-search*`, `taxonomy`:** `catalog.write`
- **`media-worker` (POST), `derive/retry`:** `jobs.manage`
- **`drive/client`, Serper key:** `settings.write`
- **`plans` (POST), `orders`:** `billing.manage`; `plans` (GET) ใช้ `admin.read`

นอก `/v1/admin` มี 3 endpoint ที่ BFF อนุญาตให้ผ่าน:
- `POST /v1/previews/lookup`: ได้ URL ของ preview CDN
- `GET /v1/waveforms/{id}/v4`
- `GET /v1/covers/{id}/image`

## Sign-in ผ่านเว็บ (`vps_auth.rs`)

1. **`POST /v1/auth/google/start`**
   - ส่ง `{redirect_uri, challenge}` (PKCE S256, 43 ตัวอักษร) ได้ URL ของ Google
   - `redirect_uri` ต้องเป็น loopback ของ desktop หรือตรงกับ `ADMIN_WEB_CALLBACK_URL` ทุกตัวอักษร ถ้าไม่ใช่ทั้งสองแบบได้ 400
   - แบบหลังจะบันทึก `client_kind = admin-web`
2. **`GET /v1/auth/google/callback`** Google ส่งกลับมาที่นี่ แล้ว Core redirect ต่อไปที่ `redirect_uri` พร้อม code
3. **`POST /v1/auth/session/exchange`**
   - ส่ง code และ verifier ได้ access และ refresh
   - ทุกครั้งที่ login สำเร็จหรือล้มเหลวจะบันทึกลง `auth_events`
4. **`POST /v1/auth/session/refresh`** และ **`POST /v1/auth/session/revoke`** ใช้ตัวเดียวกับ desktop
