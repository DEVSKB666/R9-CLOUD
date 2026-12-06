# R9-CLOUD Admin Web: ความปลอดภัย

## หลักการ

1. **Core API ตัดสินสิทธิ์ทุก request**
   - UI ซ่อนปุ่มเพื่อความสะดวกเท่านั้น ไม่ได้เป็นด่านความปลอดภัย
   - e2e ยืนยันแล้วว่า viewer ยิง PUT ตรงเข้าไปจะได้ 403
2. **เบราว์เซอร์ไม่เคยถือ token หรือ secret**
   - access และ refresh token อยู่ใน cookie ที่เข้ารหัสแล้ว และใช้ได้แค่ฝั่ง server ของ Admin Web
   - ใน bundle ฝั่ง client ไม่มีตัวแปร env ใดๆ (ไม่มี `NEXT_PUBLIC_*`)
3. **Admin Web ไม่มีช่องทางเข้าระบบโดยตรง**
   - ไม่ต่อฐานข้อมูล ไม่มี Docker socket ไม่มี shell
   - compose ตั้งให้ container เป็น `read_only` และใช้ `cap_drop: ALL`
4. **แก้ env หรือ secret จากเบราว์เซอร์ไม่ได้**
   - `app_settings` เก็บแค่ค่าที่ไม่ใช่ความลับ และตรวจ schema ฝั่ง server
   - secret ทั้งหมดอยู่ใน env ของ VPS

## Session (BFF)

| เรื่อง | การทำงาน |
|---|---|
| Cookie | `__Host-r9a_session` (ถ้าไม่ใช่ https จะใช้ `r9a_session` เฉพาะ localhost), `HttpOnly`, `Secure`, `SameSite=Strict`, `Path=/` |
| เนื้อใน cookie | AES-256-GCM, key = SHA-256(`"r9-admin:session:"` + `ADMIN_SESSION_SECRET`), มี purpose binding ทำให้เอา cookie ชนิดอื่นมาใช้แทนไม่ได้ |
| อายุ | สูงสุด 12 ชั่วโมงนับจาก sign-in (ไม่ต่ออายุอัตโนมัติ) ส่วน access token refresh ฝั่ง server ก่อนหมดอายุ |
| Sign-in flow | PKCE S256 + state เก็บใน cookie HttpOnly อายุ 5 นาที (`SameSite=Lax` เพราะต้องรอดการ redirect จาก Google); callback ต้องตรงกับ `ADMIN_WEB_CALLBACK_URL` ทุกตัวอักษร |
| Sign-out | revoke refresh token ที่ Core แล้วล้าง cookie |
| ล้างทุก session | `logout-all`, revoke ทีละ session, bulk logout ในหน้า Users |

## CSRF

ทุก method ที่ไม่ใช่ GET/HEAD ที่ `/api/*` ต้องผ่าน 3 ด่าน:
1. `Origin` ต้องตรงกับ `ADMIN_PUBLIC_URL`
2. `Sec-Fetch-Site` (ถ้ามี) ต้องเป็น `same-origin`
3. header `x-csrf-token` ต้องตรงกับ cookie `csrf` (double-submit)

e2e ตรวจทั้งกรณีไม่ส่ง token และส่ง token ผิด ได้ 403 ทั้งสองกรณี

## Proxy allowlist (`lib/server/guard.ts`)

`/api/core/*` ส่งต่อได้เฉพาะ path เหล่านี้:
- `v1/admin/*`
  - ยกเว้น `mfa/verify` ซึ่งมี route ของตัวเองเพราะต้องเปลี่ยน token ใน cookie
  - ยกเว้น `stream` ซึ่งใช้ `/api/realtime`
- `v1/categories`, `v1/previews/lookup`, `v1/waveforms/{id}/v4`, `v1/covers/{id}/image`

นอกเหนือจากนี้ได้ 404 และ path ที่มี `..`, `//` หรืออักขระแปลกจะถูกปฏิเสธ

## MFA (TOTP)

- **การเก็บ:**
  - secret เข้ารหัสด้วย AES-GCM key ชุดเดียวกับ Drive token (`connections::seal`)
  - recovery code 8 ชุดเก็บเป็น hash และใช้ได้ครั้งเดียว
  - กันการใช้ code เดิมซ้ำด้วย `last_step`
- **สิทธิ์ที่ต้องยืนยัน MFA:** `security.manage`, `releases.publish`, `backups.restore` (ดูได้จาก claim `amr = "mfa"`)
- **ทาง UI:** ปุ่มเหล่านี้แสดงเป็นปิด พร้อมข้อความบอกให้ยืนยัน MFA ก่อน
- **reset MFA ของคนอื่น:** ต้องมี `security.manage` และบันทึกลง audit ทุกครั้ง

## Audit

- **ครอบคลุม:** admin write ทุกตัวผ่าน `audit_tx`
  - ข้อมูลกับ audit อยู่ใน transaction เดียวกัน
  - บันทึก actor, action, target, before/after, reason, ip hash, user agent
- **append-only:**
  - ไม่มี endpoint แก้หรือลบ audit
  - Postgres มี trigger ปฏิเสธ UPDATE และ DELETE บน `audit_log` (CI ตรวจทุก PR)
- **Redaction (`admin::redact`):** key ที่มีคำว่า secret, token, password, apikey, api_key, credential หรือ private จะถูกแทนด้วย `[redacted]` ทั้งก่อนเขียนและตอนส่งออก
- **CSV export:** ค่าที่ขึ้นต้นด้วย `= + - @` ถูกใส่ `'` นำหน้า กัน formula injection เมื่อเปิดใน Excel
- **IP:** เก็บแค่ hash (HMAC) ไม่เก็บ IP ดิบ ส่วน analytics ใช้แค่ `CF-IPCountry`

## Rate limit

- **ฝั่ง Core (`hardening.rs`):**
  - นับแยกตาม `CF-Connecting-IP`
  - ค่าตั้งต้น 30 req/s burst 120 และ `/v1/auth/*` 20 ครั้งต่อนาที
- **ฝั่ง Admin Web:** BFF ส่งต่อ `cf-connecting-ip`, `cf-ipcountry` และ `user-agent` ของผู้ใช้ไปยัง Core ทำให้แต่ละคนมี bucket ของตัวเอง
- **ทำไมเชื่อ header นี้ได้:**
  - container `admin` เปิดพอร์ตแค่ `127.0.0.1:58799`
  - ทางเดียวที่เข้าถึงจากภายนอกได้คือ Cloudflare Tunnel และ Cloudflare จะเขียน header นี้ทับทุกครั้ง
  - **ผลตามมา:** ถ้าเปิดพอร์ตนี้สู่ภายนอกโดยตรง ต้องเพิ่ม HMAC ระหว่าง BFF กับ Core ก่อน แผนเดิมมี `ADMIN_INTERNAL_SECRET` ไว้สำหรับกรณีนี้ ตอนนี้ยังไม่ได้ใช้

## HTTP headers (`next.config.ts`)

- **CSP:**
  - `default-src 'self'`, `frame-ancestors 'none'`, `object-src 'none'`, `base-uri 'none'`, `form-action 'self'`
  - `media-src` และ `connect-src` อนุญาตแค่ `ADMIN_MEDIA_ORIGINS` ซึ่งกำหนดตอน build
  - production ไม่มี `unsafe-eval`
- **header อื่น:**
  - `X-Frame-Options: DENY`, `Referrer-Policy: no-referrer`, `X-Content-Type-Options: nosniff`
  - `Permissions-Policy` ปิดกล้อง ไมค์ ตำแหน่ง และ payment
  - HSTS (production)

## การกระทำที่ทำลายข้อมูล

- **ต้องยืนยันใน `ConfirmDialog`** และต้องใส่เหตุผลอย่างน้อย 8 ตัวอักษร
- **ลบ pack:** ต้องพิมพ์ `DELETE` ก่อน
- **restore backup:** ทำจากเว็บไม่ได้ เว็บแค่บันทึกคำขอ ส่วนการกู้จริงทำบนเซิร์ฟเวอร์ตาม runbook
- **ลบ orphan บน bucket:** ไม่มีในเวอร์ชันนี้

## ทดสอบแล้ว

- **Rust:** ตาราง role × endpoint, redirect ที่ไม่ตรงถูกปฏิเสธ, MFA gate, revoke-all, audit แก้ไม่ได้, redaction, CSV injection และ Owner ของ desktop ยังผ่านทุก endpoint เดิม
- **Playwright:** redirect เมื่อยังไม่ sign-in, viewer read-only, CSRF และ support suspend แล้วมี audit
- **Docker image:** ไม่มี auth ได้ 401, POST ไม่มี CSRF ได้ 403, path `stream` ผ่าน proxy ได้ 404, รันเป็น uid 1000
