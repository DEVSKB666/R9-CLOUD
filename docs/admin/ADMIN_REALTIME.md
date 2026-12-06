# R9-CLOUD Admin Web: Realtime

## เส้นทางของ event

```
admin write (tx เดียวกัน) ──INSERT audit_log──> trigger ──> admin_events (2 แถว: audit.created + event ของ domain)
worker / monitor ──emit()──────────────────────────────────> admin_events
                                                                │  poller ตัวเดียวทุก 500 ms, broadcast
                                                                ▼
                         GET /v1/admin/stream (SSE, กรองตาม role ต่อ connection)
                                                                │
                         /api/realtime (BFF, ส่งต่อ Last-Event-ID)
                                                                │
                         RealtimeClient: เปิด 1 connection ต่อเบราว์เซอร์ (Web Lock) แล้วแชร์ให้แท็บอื่นผ่าน BroadcastChannel
                                                                │
                         handlers.ts: patch หรือ invalidate เฉพาะ query key ที่เกี่ยวข้อง
```

- **ไม่มี event ตกหล่น:** event ของ admin write ถูกเขียนโดย trigger ใน transaction เดียวกับข้อมูล ถ้า write rollback event ก็หายไปด้วย จึงไม่มี event ของการเปลี่ยนแปลงที่ไม่ได้เกิดขึ้นจริง และไม่มีการเปลี่ยนแปลงที่ไม่มี event
- **ลำดับ:**
  - id มาจาก `admin_event_clock` เพิ่มขึ้นเรื่อยๆ ไม่ซ้ำ (Postgres ใช้ row lock ตัวเดียว SQLite ใช้ transaction)
  - client ใช้ id นี้ dedupe (LRU) และ resume
- **อายุ:** เก็บ 7 วัน (`RETENTION_MS`) และ replay ได้สูงสุด 1,000 event ต่อการต่อใหม่หนึ่งครั้ง

## Wire format (SSE)

```
id: 4182
event: user.updated
data: {"id":4182,"type":"user.updated","resourceType":"user","resourceId":"…","payload":{…},"createdAt":1765000000000}
```

| `event:` | ความหมาย |
|---|---|
| ชื่อ type | event ปกติ ชื่อ `event:` ตรงกับ `type` (ตารางด้านล่าง) |
| `hello` | ต่อครั้งแรกโดยไม่มี `Last-Event-ID` ได้ id ล่าสุดและ role |
| `ready` | replay จาก `Last-Event-ID` เสร็จแล้ว ถ้าเป็นการต่อใหม่ client จะ invalidate ข้อมูลที่อาจพลาดไป |
| `resync` | `Last-Event-ID` เก่าเกินระยะเก็บหรือเกิน replay limit ให้โหลดข้อมูลใหม่ทั้งหมด |
| `reauth` | token ใกล้หมดอายุ ให้ปิด connection แล้วต่อใหม่ผ่าน BFF (BFF จะ refresh token ให้) |
| comment `heartbeat` | ทุก 15 วินาที กัน proxy ตัด connection |

## Event types

| type | resource | permission ที่ต้องมีถึงจะเห็น | ที่มา |
|---|---|---|---|
| `audit.created` | audit | audit.read | ทุกแถวใน `audit_log` |
| `user.updated` | user | users.read | `account.*` |
| `session.ended` | user | users.read | `session.*` |
| `staff.updated` | user | security.manage | `staff.*`, `mfa.*` |
| `billing.updated` | billing / user | billing.manage | `credits.*`, `plan.*`, `charge.*`, `invoice.*`, `checkout.*`, `customer.*` |
| `pack.updated` / `artist.updated` / `library.updated` | pack / artist / asset | admin.read | `pack*`, `artist.*` และอื่นๆ |
| `source.updated` | source | admin.read | `source*`, `drive*`, `sampledrive*`, `archive*` |
| `settings.updated` | setting | admin.read | `settings.*`, `flag.*` |
| `job.updated` | job | admin.read | `job*` (retry/cancel) |
| `job.failed` / `job.completed` / `job.stats` / `job.reanalyze` | job | admin.read | worker |
| `notification.created` / `notification.updated` / `notification.announce` | notification | admin.read | กฎแจ้งเตือน, ประกาศ |
| `service.down` / `service.health.changed` | service | admin.read | monitor (heartbeat stale) |
| `metrics.updated` | system | admin.read | monitor ทุก 3 วินาที ไม่เก็บลงตาราง จึงไม่ replay |
| `release.updated` / `plugin.updated` / `storage.updated` / `backup.updated` | ตามชื่อ | admin.read | ตาม action |
| `audit.exported` | audit | audit.read | `audit.export` |

- **ไม่มีข้อมูลลับใน payload:** `before` และ `after` ผ่านการ redact เดียวกับ audit
- **viewer เห็นแค่สิ่งที่ตัวเองมีสิทธิ์:** Core กรองตาม role ของแต่ละ connection ก่อนส่ง (`visible()`)

## พฤติกรรมของ client (`lib/realtime/client.ts`)

- **หนึ่ง connection ต่อเบราว์เซอร์:**
  - แท็บที่ถือ Web Lock เป็น leader และแชร์ event ให้แท็บอื่นผ่าน BroadcastChannel
  - leader ปิด แท็บถัดไปรับ lock แล้ว resume จาก id ล่าสุด
- **ต่อใหม่:** ใช้ exponential backoff + jitter สูงสุด 30 วินาที และส่ง `Last-Event-ID` ไปด้วย
- **Fallback:**
  - ต่อไม่ได้ตั้งแต่ครั้งที่ 3 ขึ้นไป หรือไม่ได้ข้อมูลเกิน 45 วินาที → เปลี่ยนเป็น polling `/v1/admin/events` ทุก 15 วินาที
  - SSE กลับมาได้ → หยุด polling
- **สถานะ** แสดงบน topbar มี 5 ค่า: connecting / live / reconnecting / polling / offline
- **อัปเดตแบบเจาะจง:**
  - patch แถวเดียวใน cache ของรายการ หรือ invalidate เฉพาะ key ของ resource นั้น
  - `metrics.updated` เขียนลง cache ของ `/system` โดยตรง
  - ได้ `resync` จึง invalidate ทั้งหมด
- **401:** ไปหน้า sign-in **403:** หยุดต่อ (บัญชีไม่ใช่ staff แล้ว)

## ข้อกำหนดของ proxy

SSE ต้องไม่ถูก buffer:
- **BFF:** ตอบด้วย `Cache-Control: no-store, no-transform` และ `X-Accel-Buffering: no`
- **Cloudflare Tunnel:** ส่งต่อได้ทันที
- **nginx:** ต้องมี `proxy_buffering off` (ดูตัวอย่างใน ADMIN_DEPLOYMENT.md)

## การทดสอบ

- **Rust** (`admin_tests`, `admin_module_tests`) ทดสอบทั้ง SQLite และ PostgreSQL:
  - replay ด้วย `Last-Event-ID`
  - ได้ `resync` เมื่อ id เก่าเกินช่วงเก็บ
  - กรองตาม role
  - ลำดับของ clock
- **Vitest:** backoff, dedupe, parser ของ SSE
- **Playwright:** แก้ settings ในแท็บหนึ่ง แล้วอีกแท็บเห็นแถว audit ใหม่โดยไม่ต้อง reload
