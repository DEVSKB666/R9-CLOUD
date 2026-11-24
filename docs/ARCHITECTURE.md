# โครงสร้างการทำงาน

```mermaid
flowchart LR
  D[Google Drive: Owner roots] --> C[Axum: metadata scan + on-demand media]
  C --> A[Range preview + selected-file staging]
  C --> E[Monotonic revision + SSE]
  E --> M[Mac: SQLite catalog]
  A --> P[Preview cache: 4 GB]
  A -->|selected original + SHA-256| V[Permanent DAW library]
  V -->|native file drag| W[FL Studio / Ableton / DAW]
```

`crates/library` ดูแล SQLite/FTS5, immutable file preparation, storage boundaries, audio decode/analysis และ Drive graph/ZIP validation `src-tauri` ดูแล Keychain, native audio, native drag, streamed transfer และ sync metadata `crates/server` ดูแล Google credential, Auth/JWKS, server-assigned Owner/customer roles, account approval, jobs, catalog events, signed media และ audit

## ไฟล์และ identity

Sample จาก Drive ใช้ file ID + content checksum/version เป็น identity เปลี่ยนชื่อโดยเนื้อหาเดิมจึงไม่เปลี่ยน ID เวอร์ชันใหม่แยกเป็น sample ใหม่และซ่อนเวอร์ชันเก่าในแคตตาล็อก ไฟล์ที่ใช้แล้วอยู่ต่อ Pack มี ID ตาม root/folder ไม่รวมแพ็กที่ชื่อเหมือนกัน ลูกค้าเก็บ pack ID แยกจากชื่อแสดง

เนื้อหาเหมือนกันใช้ alias อ้างไฟล์ถาวรเดียวได้ โดยยังเก็บ metadata/pack ของแต่ละรายการ ไฟล์ถาวรใช้ SHA-256/spec เป็น identity และเขียนแบบ staging + atomic rename ชื่อหรือตำแหน่ง cloud ไม่ใช่ path ที่ส่งให้ DAW

การดาวน์โหลดที่ผู้ใช้ร้องขอถูกเก็บใน jobs รับครั้งละหนึ่งต้นฉบับ ตรวจ Content-Range/ขนาด/hash ก่อน pin เมื่อเปิดแอปใหม่จะลองงานเดิมหลังบัญชีมีสิทธิ์ โดย retry อัตโนมัติจำกัดจำนวน ไม่สร้างงานดาวน์โหลดจากการเปิดแพ็ก/ซิงก์ metadata

## Realtime และคิว

Google Changes cursor ถูกเก็บบนเซิร์ฟเวอร์ Full scan ใช้ generation และ reconcile ไฟล์ที่หายไป งานสารบัญ ZIP เก็บใน `source_jobs` และ retry พร้อม backoff; ยกเลิก audio jobs ที่เคยรับต้นฉบับทั้งคลังแล้ว, งาน running กลับเป็น retry เมื่อเริ่มเซิร์ฟเวอร์ใหม่ ประมวลผลครั้งละหนึ่งงาน

เผยแพร่ metadata พร้อม analysisState=pending ก่อนรับเนื้อหาได้ พรีวิวอ่านบางช่วงของ Drive ผ่าน Range และถอดเสียงในหน่วยความจำ ไม่สร้างต้นฉบับบนดิสก์ ต้นฉบับเต็มรับเฉพาะคำขอใช้งานที่ตรวจสิทธิ์แล้ว catalog event มี sequence เพิ่มใน transaction เดียวกับการเผยแพร่ แอปดึง delta ทีละ 200 entries และบันทึก cursor พร้อมข้อมูลใน SQLite transaction เดียว SSE เป็นสัญญาณให้ดึง delta มี heartbeat และ reconnect พร้อม Last-Event-ID หาก SSE ใช้ไม่ได้ แอปดึง delta ใหม่ระหว่าง reconnect

ใช้ backend/worker instance เดียวในรุ่นนี้ ยังไม่มี distributed job lease, Google push webhook, CDN preview distribution หรือการทดสอบโหลดหลายลูกค้าพร้อมกัน

## ขอบเขตสิทธิ์

| ฝ่าย | สิทธิ์ |
|---|---|
| ผู้เยี่ยมชม | metadata ที่ published และ preview ที่เซิร์ฟเวอร์ออกลิงก์ให้ |
| ลูกค้า pending | ข้อมูลบัญชีตัวเอง/พรีวิว ยังรับต้นฉบับไม่ได้ |
| ลูกค้า active | รับต้นฉบับจาก source ที่เผยแพร่ ใช้ไฟล์ที่ pin แล้วออฟไลน์ |
| Owner | UUID ที่กำหนดฝั่งเซิร์ฟเวอร์ + JWT ที่ตรวจลายเซ็นแล้ว จัดการ roots, อนุมัติ/ระงับลูกค้า, ดู audit |

- ไม่มี personal Drive/import/AI/Stacks/Layer/payment command ใน Tauri capability/invoke handler
- Frontend ไม่มี shell หรือ generic filesystem plugin; Rust ตรวจ canonical paths/storage roots ซ้ำ
- Remote request ออกได้เฉพาะ HTTPS หรือ loopback API origin; ไม่ตาม redirect สำหรับ signed media; URL ต้นฉบับต้องเป็น backend media หรือ R2 HTTPS ที่อนุญาต
- Token เก็บใน macOS Keychain ข้อมูล public connection/preferences เก็บ SQLite การเปลี่ยน API/Auth origin sign out และล้าง remote cursor
- Google/database/R2 secrets อยู่ backend; JWT ตรวจ RS256/ES256, issuer, audience, exp/nbf, UUID และ role
- Root config กับ audit outbox commit พร้อมกันใน cloud SQLite แล้ว replay ไป customer DB แบบ idempotent การอนุมัติบัญชีและ audit ใช้ SQL transaction เดียวกัน
- Postgres tables ของระบบเปิด RLS และ revoke direct anon/authenticated grants; เข้าผ่าน Axum เท่านั้น
- Media URL เซ็น HMAC แยก sample/kind/expiry อายุ 180 วินาที คีย์สุ่มต่อ process การ restart ทำให้ลิงก์เดิมใช้ไม่ได้

ระบบไม่ได้ยึดคืนไฟล์ที่ใช้แล้ว และไม่ได้รับประกันว่าโปรเจกต์ที่อ้าง external drive จะเปิดได้เมื่อถอด drive ต้อง collect/copy เสียงเข้าโปรเจกต์ก่อนย้ายเครื่อง


## นโยบาย on-demand ปัจจุบัน

ไม่มี background audio job ที่ดาวน์โหลดต้นฉบับทุกเสียง งาน ZIP อ่านสารบัญและประกาศรายการสมาชิกเท่านั้น `analysisState` เป็น pending/ready/failed ข้อมูล waveform/BPM/key อัปเดตผ่าน delta เมื่อฟังหรือรับต้นฉบับ Preview และ original ใช้เส้นทางแยกกัน ดู [ON-DEMAND.md](ON-DEMAND.md)

Backend preview cache 256 MB และ staging 2 GB/15 นาที มี lease ป้องกันการลบไฟล์ที่กำลังส่ง ไม่ใช้ permanent vault ของ backend สำหรับไฟล์ใหม่ Native vault เก็บเฉพาะเสียงที่ผู้ใช้เลือกใช้และไม่ถูกล้างโดยนโยบายนี้

## Drive ingestion และ asset metadata (พฤศจิกายน 2026)

เพิ่ม `metadata.rs`, `covers.rs`, `presets.rs`, `connections.rs` และ `drive_extract.rs` พร้อม migration 002–004; ต้นฉบับยังอยู่ Drive แยกจาก private Supabase cover bucket และคลังถาวรของ native client

`asset_registry` แยก sample/preset และใช้ logical key เดิมข้าม content version ข้อมูลอัตโนมัติอยู่ `asset_metadata_base`; `metadata_overrides` เก็บ Owner choices รายช่อง; `asset_metadata_effective` เป็น projection สำหรับ list/search ลด SQL ต่อรายการ Manual metadata ไม่เปลี่ยน filename/content hash/vault path Root graph และ local search projection ยังใช้ SQLite ใน persistent backend data directory

Extraction worker ใช้ central directory ที่มีขอบเขต + seekable Range source อ่าน ZIP64, manifest/Drive file IDs ที่ idempotent และ resumable upload session ที่เข้ารหัส ไฟล์ verified ถูกผูกกลับใต้ watched root เดิมผ่าน virtual parents เพื่อให้ pause/remove source ควบคุมได้ตามเดิม ปลายทาง Drive ทุก folder ตรวจ appProperties และ parent ก่อนเขียน มี worker เดียวในรุ่นนี้

FST เป็น opaque asset และมี native delivery/drag/export/reveal ของตัวเอง ไม่ผ่าน audio analysis/render ตัว parser อ่าน header/events ที่มีขอบเขตและ seek ข้าม plugin state UI แสดง unknown/partial ตามหลักฐาน

รายละเอียดการตั้งค่า ขอบเขต และผลตรวจปัจจุบันอยู่ใน [SETUP](SETUP.md) และ [VALIDATION](VALIDATION.md)
