# ตั้งค่า Google Drive และ Supabase

สถานะเครื่องนี้ (11 พฤศจิกายน 2026): เชื่อมโปรเจกต์ Supabase จริง `SampleVault-Dev` ที่ Singapore บน Organization แผน Free แล้ว Backend ใช้ PostgreSQL session pooler พร้อม `sslmode=verify-full` และ CA จาก Supabase ตรวจตาราง 33 รายการ เปิด RLS ครบและไม่มี table grant ให้ `anon`/`authenticated` สร้าง private bucket `samplevault-covers` แล้ว บัญชี Owner ตั้งแล้ว รุ่นปัจจุบันใช้ Google Login และ role จาก backend โดยไม่มีขั้น MFA แยก Drive ของ Owner เชื่อม OAuth แล้ว และ primary root สแกนเสร็จ 16 source samples โดยไม่มี error ในการตรวจล่าสุด UI preview ยังคงใช้ข้อมูลจำลอง

`.env` และข้อมูลตั้งค่าภายใน `data/cloud/setup/` เป็นไฟล์ส่วนตัว 0600 ไม่รวมใน Git หรือแอป ห้ามคัดลอก secret key/Database URL เข้า React

### Google Login และบทบาทบัญชี

หน้า login ใช้ Google เป็นปุ่มหลัก เปิด system browser แล้วกลับเข้าแอปด้วย PKCE S256 ผ่าน loopback port/path สุ่ม แอปที่ติดตั้งเก็บ token ใน macOS Keychain โดยไม่ส่ง token ให้ React ปิดหน้า login หรือกดยกเลิกจะยกเลิก listener ตั้งเวลาไว้ 5 นาที มีอีเมลและรหัสผ่านเป็นทางเลือก

เมื่อเปิดด้วย `npm run desktop` ตัวเปิด dev เก็บ session ใน RAM ทำให้ Rust rebuild และรีโหลดต่อได้โดยไม่ถาม Keychain พอปิดตัวเปิด dev หรือออกจากระบบ session จะถูกล้าง เปิดใหม่แล้วเข้าสู่ระบบด้วย Google ได้ตามปกติ

Supabase Google provider ใช้ Web OAuth client เดิม เพิ่ม authorized redirect URI `https://<project-ref>.supabase.co/auth/v1/callback` และ Supabase Auth Redirect URLs อนุญาต `http://127.0.0.1:*/auth/callback/*` เปิดตรวจ nonce ตามเดิม ไม่ต้องตั้ง authenticator แยกใน SampleVault

`OWNER_USER_ID` คือ Auth UUID ที่ backend กำหนดไว้ Session ส่ง `role: owner | customer` จาก UUID ที่ผ่าน JWT verification ไม่รับ Owner จาก user metadata, request header หรือ React บัญชี Google email เดียวกับบัญชีที่ยืนยันแล้วเชื่อม identity เดิมโดย Supabase; ต้องตรวจ UUID จริงหลัง login ครั้งแรก

ลูกค้าและผู้เยี่ยมชมไม่เห็นเมนู Owner, cloud sources หรือ Connections ใน Settings Owner มีเมนูเหล่านี้ ทุก Admin API ยังตรวจ Owner ฝั่ง backend ลูกค้าใหม่เป็น pending จน Owner อนุมัติ ก่อนรับต้นฉบับ

แอปรับเฉพาะ Supabase URL/public key ผ่าน `/v1/auth/config` ของ backend ได้ก่อน login ลูกค้าไม่ต้องกรอกค่าการเชื่อมต่อ build ที่จะใช้กับ cloud backend ต้องกำหนด public `SAMPLEVAULT_API_URL` ให้ตรงบริการจริง รุ่น dev ใช้ localhost

Google Login ขอเฉพาะ identity ของบัญชี ส่วนปุ่ม Connect Drive ในหน้า Owner เป็นอีก flow และขอสิทธิ์อ่านต้นฉบับ/จัดการไฟล์ที่แอปสร้าง การ login ของลูกค้าไม่เชื่อม Drive ของลูกค้า

สคริปต์ `npm run cloud:owner` เป็นตัวช่วย bootstrap/fallback แบบส่วนตัวสำหรับผู้ติดตั้งระบบเดิม ไม่ใช่ขั้นตอนที่ลูกค้าต้องทำ ไม่มี MFA แยกตามข้อกำหนดล่าสุด

## ตั้งค่าครั้งแรก

1. สำหรับเครื่อง/โปรเจกต์ใหม่ สร้าง Supabase project ทดสอบ เลือก Singapore ตามแผนโดยยังไม่เปิดค่าใช้จ่าย กำหนดบัญชี Owner ใน Auth เปิด Google provider และใช้ JWT signing แบบ RS256/ES256
2. เตรียม project URL, publishable/anon key, secret/service_role key, PostgreSQL URI และ UUID ของ Owner เพื่อกรอกในเครื่อง ไม่ส่ง secrets ในแชต
3. สร้าง Google Cloud project เปิด Drive API และ Web application OAuth client ตั้ง consent screen/test users ให้บัญชี Owner ใช้งานได้
4. Authorized redirect URI สำหรับทดสอบ: `http://127.0.0.1:8787/v1/oauth/google/callback` ถ้าใช้ HTTPS backend ให้เปลี่ยน `PUBLIC_API_URL` และ `GOOGLE_DRIVE_REDIRECT_URI` ให้ตรงกับ Google Cloud ทุกตัวอักษร
5. รัน `npm run cloud:setup` โปรแกรมซ่อน secret ขณะพิมพ์และเขียน `.env` แบบ 0600 หากเว้น DATABASE_URL จะใช้ SQLite ต่อ `.env` ถูกกันจาก Git และไม่รวมในแอป
6. ตรวจรายการที่ขาดด้วย `npm run cloud:check` โดยไม่แสดงค่า secret จากนั้นเปิด backend ด้วย `npm run server`
7. เปิดแอปด้วย `npm run desktop` → เข้าสู่ระบบด้วย Google ของ Owner → แอปแสดงเมนู Owner ตาม role จาก backend ส่วน public Auth config โหลดจาก backend ได้อัตโนมัติ
8. หน้า Owner → แหล่งเสียงบนคลาวด์ → เชื่อมต่อ Google Drive เบราว์เซอร์ขอ `drive.readonly` และ `drive.file` พร้อม offline access แล้วกลับมาดูสถานะในแอป
9. เพิ่ม primary root และ root อิสระอื่นได้สูงสุด 32 แหล่ง โฟลเดอร์ที่ซ้อนกันถูกปฏิเสธ ลูกค้าเพิ่มแหล่งเองไม่ได้

Database/Google/Supabase secret อยู่ backend เท่านั้น Backend เก็บ refresh token/upload session แบบ AES-GCM โดย key อยู่ใน `CLOUD_DATA_DIR/secrets` สิทธิ์ directory 0700/file 0600 สำรองและจำกัดการเข้าถึง directory นี้เช่นเดียวกับ secret อื่น

Google consent สถานะ Testing อาจทำให้ refresh token หมดอายุ ให้เชื่อมใหม่โดยคิวเดิมยังคงอยู่

หากดาวน์โหลด Web OAuth client JSON จาก Google Cloud แล้ว นำเข้าค่าในเครื่องได้ด้วย `python3 scripts/configure-cloud.py --google-client /path/to/client_secret.json` ตัวนำเข้าตรวจ redirect URI ก่อนเขียน `.env` แบบ 0600 เก็บค่า Supabase เดิมไว้ และไม่แสดง secret ไม่ต้องอัปโหลด JSON เข้าแชต

หาก Save dialog ของ macOS ใช้ไม่ได้ และตั้ง public Client ID แล้ว ใช้ `python3 scripts/import-google-local.py` เปิดลิงก์ที่โปรแกรมแสดง วาง secret จาก Google Cloud ในช่องซ่อนค่าแล้วนำเข้า หน้าใช้เฉพาะ `127.0.0.1` พอร์ตสุ่มพร้อมลิงก์สุ่ม ตรวจ Host/Origin ไม่บันทึก request log และปิด server หลังนำเข้าหนึ่งครั้งหรือครบ 10 นาที ไม่เปิด route นี้ใน backend หรือแอปลูกค้า Secret อยู่เฉพาะ `.env` 0600 ไม่จำเป็นต้องบันทึกใน browser password manager

## วิธีจัดการ ZIP ต่อ root

| วิธี | การทำงาน |
|---|---|
| `off` | ข้าม ZIP |
| `index` | โหมดเดิมสำหรับ ZIP ไม่เกิน 512 MB ตรวจ metadata/พรีวิวตามต้องใช้ ไม่เขียนกลับ Drive |
| `extract-drive` | ZIP/ZIP64 ไม่เกิน 50 GiB แตกผ่าน RAM และ resumable upload ทีละ 8 MiB เขียนเฉพาะโฟลเดอร์ app-owned `SampleVault Extracted` |

โหมดแตกกลับ Drive จำกัด expanded total 200 GiB, 100,000 entries และ central directory 128 MiB รองรับ Stored/Deflate แบบไม่เข้ารหัส รักษา ZIP ต้นฉบับและโครงสร้างโฟลเดอร์ เก็บเสียง .fst รูป เอกสารและ resources ที่อนุญาต ข้าม executable/script/ZIP ซ้อน ปฏิเสธ traversal, symlink, ชื่อปลายทางซ้ำและ multi-disk ZIP

หน้าคิวแสดงความคืบหน้า พัก/ทำต่อ/ลองใหม่ได้ Resume อ่านและคำนวณ CRC/SHA ของ entry จากต้นอีกครั้ง แต่ส่งขึ้น Drive เฉพาะช่วงที่เซิร์ฟเวอร์ยืนยันแล้วยังขาด เผยแพร่เฉพาะไฟล์ที่ผ่าน CRC, ขนาด, Drive SHA-256, ตำแหน่งปลายทางและ content version

## หมวดหมู่และปก

โฟลเดอร์ชั้นแรกเป็นแพ็ก โฟลเดอร์ย่อยสร้างหมวดและ parent อัตโนมัติ ชื่อ/path ช่วยแนะนำเครื่องดนตรี แนวเพลงและ BPM/key ที่อ่านได้ หน้า Owner → จัดการคลัง แก้ทีละไฟล์/หลายไฟล์ สร้างหมวดใหม่ กำหนดให้ sample/preset และ reset แยกช่องได้ การแก้เองอยู่ข้าม sync/content version

เลือกปกรายไฟล์/ทั้งแพ็ก รองรับ JPEG/PNG/WebP ไม่เกิน 10 MiB/16 ล้านพิกเซล สร้าง WebP 256/1024 px ลบ metadata เดิม สร้าง/ตรวจ private bucket `samplevault-covers` ใน Supabase Storage เมื่อตั้งค่าและใช้งานครั้งแรก

ลำดับปก: เลือกเองรายไฟล์ → เลือกเองทั้งแพ็ก → ปกฝังในเสียงที่อ่านพบระหว่างฟัง → ภาพชื่อเดียวกับไฟล์หรือ cover/folder/front/artwork ในโฟลเดอร์/แพ็ก → ปกกราฟิกเดิม ปกใน container ที่ probe อ่านไม่ได้ใช้ fallback ต่อ Normalize รูปจาก Drive ทีละภาพและ retry เมื่อเน็ตสะดุด

## Presets และ DAW

หน้า Presets รับ `.fst` จาก root/ZIP อัตโนมัติ Rust อ่าน metadata โดยไม่เปิด FL Studio/รันปลั๊กอิน รองรับข้อมูล mixer format 64 ที่ตรวจยืนยันแล้ว แสดง saved-with version, ลำดับ FX/ช่องว่างและ external requirements ที่ไม่ซ้ำ รูปแบบอื่นยังส่งไฟล์แบบ opaque และแสดง unsupported/unknown ตามจริง ไม่เดา minimum FL version

Preview เสียงอ่านบางช่วงและถอดไม่เกิน 12 วินาที รับต้นฉบับเต็มเฉพาะ Prepare/Export/ลาก Native drag ต้องมีไฟล์จริงในเครื่อง หากปล่อยเมาส์ก่อนพร้อม จะแจ้งให้ลากอีกครั้ง ไฟล์ที่เลือกใช้เก็บถาวรและไม่ถูกลบด้วยการล้าง cache/ออกจากบัญชี/เปลี่ยน root

## ขอบเขตทดสอบ

ใช้ backend/worker instance เดียว พร้อม persistent `CLOUD_DATA_DIR` แม้ใช้ PostgreSQL บน Supabase root graph/local projections/encryption key ยังต้องอยู่ใน directory นี้ Backend บน Mac ต้องเปิดและออนไลน์ขณะซิงก์/แตก ZIP ส่วนไฟล์ที่เตรียมแล้วใช้ offline ได้

ตรวจ Drive ทุก 30 วินาทีแล้วใช้ SSE แจ้ง revision เวลารวมเครือข่าย/คิว ไม่ใช่ webhook ทันที Backend preview cache 256 MiB, selected staging 2 GiB/15 นาที, พื้นที่สำรอง 10 GiB; แอป preview cache เริ่ม 4 GiB, cover cache 128 MiB แยกจากคลัง DAW

ก่อนขยาย cloud หลาย instance ต้องเพิ่ม worker lease/shared storage, HTTPS, backup และ monitoring การย้ายโปรเจกต์ยังต้องรวมเสียงผ่าน DAW เช่น Collect All and Save ไม่มี Stripe/AI/Layer/Stacks ในรุ่นนี้

อ้างอิง: [Google scopes](https://developers.google.com/workspace/drive/api/guides/api-specific-auth), [resumable upload](https://developers.google.com/workspace/drive/api/guides/manage-uploads), [Supabase Storage](https://supabase.com/docs/guides/storage/security/access-control), [Google Login](https://supabase.com/docs/guides/auth/social-login/auth-google), [PKCE](https://supabase.com/docs/guides/auth/sessions/pkce-flow)
