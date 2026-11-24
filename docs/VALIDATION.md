# ปรับ waveform/filter/ฐานข้อมูลจริง — 11 พฤศจิกายน 2026 รอบตรวจล่าสุด

## 12 พฤศจิกายน 2026 — ชื่อเต็มตาม Drive และค้นปก

- ใช้ชื่อเต็มของ ZIP/โฟลเดอร์เป็นชื่อแพ็ก ลบเฉพาะนามสกุล archive และช่องว่างซ้ำ ไม่รวมคนละผลิตภัณฑ์ด้วยชื่อผู้ผลิตอย่างเดียว เก็บเลข Vol. และรองรับ bundle หลายแพ็ก ชื่อบนการ์ดขึ้นบรรทัดใหม่ได้
- ตรวจฐานข้อมูล native หลัง backend migration รุ่น 7 และ catalog sync จริง: `Brighter Days Future Bass Sample Pack` หนึ่ง pack ID / 497 เสียง และ `AMECK ZIDAN - GOYANG (JDM Sample Pack)` หนึ่ง pack ID / 709 เสียง เหลือ 11 pack IDs ที่ไม่ถูก remove ในคลังชุดปัจจุบัน ทั้งสองชื่อตรง source ZIP ใน Drive ไม่ใช่ข้อมูล preview จำลอง โฟลเดอร์ย่อยยังเก็บใน `folderPath`; organization error ว่าง
- เพิ่ม Serper Google Images fallback และ Owner → Catalog → Automatic pack artwork สำหรับใส่ API key แบบ password ฝั่ง server เข้ารหัส credential ใช้ปก manual/Drive ก่อนเสมอ ตรวจ ancestor folder เพื่อพบปกแม้เสียงอยู่ชั้นล่าง ค้นด้วยชื่อเต็ม จำกัด 25 queries/day และเก็บภาพ normalized ใน private cover storage ยังไม่มี Serper API key จึงไม่ได้ทดสอบค้น/ดึงปกจริง และไม่อ้างว่าแพ็กได้รับปกเว็บแล้ว
- TypeScript ผ่าน; UI 29 tests ผ่านเมื่อรันหนึ่ง worker (การรันขณะ compile พร้อมกันครั้งหนึ่ง timeout ก่อนโหลดข้อมูลใน SampleDrive test); regression SQL pack-list ผ่าน ตรวจ scroll ด้วย Chrome headless ที่ 1280×800, 1024×600, 760×560: wheel เลื่อนได้ 900 px, รายการสูง 290 px, แถวสุดท้ายพ้น player, ไม่มี horizontal overflow หรือ page error ผลอยู่ `artifacts/pack-layout/` เป็น web preview ไม่ใช่ภาพยืนยัน native window
- เปิด backend/native development พร้อม Vite อีกครั้ง ไม่สร้าง release bundle/DMG ขนาด target ประมาณ 3.5 GiB และพื้นที่ว่างประมาณ 10 GiB
- ชุด server ที่กรอง `cover` รอบสุดท้ายผ่าน 6 tests / ข้าม live-host 1 รายการ รวม normalize, private/inherited covers, full-title matching และ ZIP ingestion fixture; รายงาน physical registry หลังทำงานจริง complete 15 / failed 0 / pending 0 จำนวนนี้เฉพาะไฟล์ที่ระบบย้ายจัดโฟลเดอร์เอง ไม่ใช่จำนวนเสียงทั้งหมดในคลัง

- Rust workspace ผ่าน 74 tests (native 11, preset parser 5, analysis/filter 3, cloud/archive 9, persistence 6, server 40) และ UI 23 tests; TypeScript ผ่าน ไม่มี release build/package/install
- Regression กับ PostgreSQL จริงแบบ session-local temporary table + rollback: สลับ NULL/136.5/NULL/80/174/NULL บน prepared statement เดิมผ่าน แก้ SQLx Any 0.8.6 ที่แปลง nullable Double เป็น float4 ในทุกจุดที่เขียน BPM โดย bind เป็น TEXT + explicit CAST; ไม่เปลี่ยน schema หรือข้อมูลต้นฉบับ
- หลังรีสตาร์ต dev พบ primary Drive root สแกนเสร็จ initialized=true/error=NULL และ 16 source samples มี waveform พร้อมทั้งหมด ตรวจพรีวิวจริงหนึ่งเสียง HTTP 200/WAV 768,068 bytes: ครั้งแรกที่ cache ไม่พร้อม 7,745 ms, ครั้งถัดไป 6 ms ตัวเลขนี้เป็นหนึ่งเสียง ไม่ใช่ p95 หรือการรับประกันทุกไฟล์
- Catalog delta เดิมทำ SELECT แยกสูงสุด 200 ครั้งและ timeout ในการตรวจ 5–15 วินาที เปลี่ยนเป็น LEFT JOIN query เดียว ตรวจหน้า 175 events ประมาณ 995 ms บน PostgreSQL/Supabase จริง ยังไม่ถึงเป้าหมาย 200 ms สำหรับ cloud sync (ต่างจาก local search benchmark)
- เพิ่ม background preview queue, single-flight/2 slots, preload เฉพาะ small preview, last-play-request guard, ไม่เปลี่ยน loading ทั้งตารางเมื่อ metadata อัปเดต, pack links, filter chip แยก และซ่อน root label ใน public pack name
- ZIP extraction จำกัด 2 streams, RAM Range cache 4 pages ตรวจ version และ ownership; index header ใช้ 64 KiB/120s พร้อมบันทึก bounded entry ranges เพื่อ preview ครั้งถัดไปไม่วนอ่าน directory ทั้ง archive ทดสอบ synthetic HTTP/ZIP fixture ผ่าน ส่วนการเร่ง ZIP บน Drive จริงยังอยู่ระหว่างลอง และมี archive ที่ถูกปฏิเสธ unsafe path ไม่ลดการตรวจ path เพื่อให้ผ่าน
- ไม่อ้างว่า BPM/key เทียบเท่า Splice ทุกเสียง ชุดจังหวะจำลอง 80/100/120/128/136/174 BPM ผ่าน tolerance 0.8 BPM และไม่มีผลลัพธ์สำหรับ silence; ชื่อไฟล์รองรับ producer formats/flat enharmonics และไม่ใช้ take/frequency/เลขกำกวม

---

# ผลตรวจล่าสุด — 11 พฤศจิกายน 2026

ไม่มี release build, app bundle หรือ installer ใหม่ในรอบนี้ ตรวจด้วย dev/test binaries และ Vite development เท่านั้น

## Google Login และ role ล่าสุด

ผู้ใช้เปลี่ยนข้อกำหนดเป็น Google Login โดยไม่มี MFA แยก เพิ่ม native PKCE S256, listener loopback พอร์ต/path สุ่ม, ตรวจ Host/path/code, timeout/cancel และบันทึก Supabase session ใน Keychain หลัง backend ตรวจบัญชีแล้ว Role `owner/customer` มาจาก UUID ฝั่ง backend ไม่รับจาก user metadata UI ซ่อน Owner และ Connections สำหรับ guest/customer และออกจากหน้า Owner เมื่อ role เปลี่ยน

Backend 38 tests, native PKCE 3 tests และ UI 20 tests ผ่าน TypeScript/syntax/fmt ผ่าน ตรวจ Owner session กับ Supabase จริง: `/v1/me` ส่ง role owner และ Admin sources/Drive connection ตอบ 200 โดยไม่มี MFA แยก Public auth bootstrap เปิดเผยเฉพาะ URL/public key

เปิด Google provider จริงและตั้ง loopback redirects ใน Supabase แล้ว ตรวจ authorize endpoint ส่งไป Google ด้วย callback ของโปรเจกต์ และ scopes email/profile; Google ตอบ redirect 302 โดยไม่รายงาน redirect_uri_mismatch ยังไม่ได้ยืนยันการเลือกบัญชี Google จนจบ PKCE กลับเข้าแอป หรือให้สิทธิ์ Drive จริง

ย้าย `/Applications/SampleVault.app` และสำเนาเก่า `target/debug/bundle/macos/SampleVault.app` ไป Trash แล้ว ไม่ลบคลัง DAW เปิด dev executable โดยตรง ตรวจ runtime page navigation Started/Finished ที่ `http://127.0.0.1:1420` แล้ว ตัวช่วย `npm run desktop` ใช้ Vite ที่รันอยู่ได้และระบุ URL live source โดยตรง เครื่องมือ CUA ไม่ค้นพบโปรเซส dev ที่ไม่มี app bundle จึงยังไม่มีภาพยืนยันหน้าต่าง dev ล่าสุดจากเครื่องมือ

## ผ่านแล้ว

- Rust workspace 64 tests ผ่านครบ: native 8, FST parser 5, Drive/ZIP library 9, persistence 6, backend 36 หลังจากนั้นเพิ่ม regression test pause root/legacy ZIP switch อีก 1 รายการและผ่าน รวม Rust 65 รายการ
- TypeScript strict check, Vitest 18 tests และ `cargo fmt --all --check` ผ่าน รวมอัตโนมัติ 83 รายการ
- Local HTTP Drive fixture ใช้ scanner/Range reader/ZIP manifest/uploader/publisher จริง ตัดการเชื่อมต่อหลัง chunk 8 MiB แล้ว resume โดยไม่ส่ง chunk เดิมซ้ำ ตรวจ CRC+SHA+location, รักษา ZIP, publish .fst และ reconcile หลังสแกนใหม่ โดยไม่มี ZIP/staging ต้นฉบับบนดิสก์
- Metadata overrides: ลูกค้าเขียนไม่ได้, Owner ตรวจ UUID ฝั่ง backend, bulk ตรวจทุก target ก่อนเปลี่ยน, ห้าม filename/path, rename/new version รักษาค่าที่แก้เอง, reset คืนค่าล่าสุด, category assignment และ audit
- OAuth: state/PKCE S256 ผูก Owner, verifier/refresh/upload secrets เข้ารหัส, flow ใช้ซ้ำถูกปฏิเสธ, ciphertext แก้แล้วถอดไม่ได้ ใช้ callback ปฏิเสธสิทธิ์จำลอง ไม่ได้แลก token จริง
- Local Supabase Storage fixture: upload เกิน default JSON limit แล้วตรวจภาพ, normalize 256/1024 WebP, ปกโฟลเดอร์อัตโนมัติ, manual pack/item precedence/reset, private bucket และไม่ออก signed URL ให้ปกที่ไม่ผูก published asset หรือ unpublish แล้ว
- FST: synthetic fixtures และไฟล์ตัวอย่างใน Downloads ของเครื่อง อ่าน saved-with `21.2.2.3914`, 9 occupied slots/empty slot 4 (เริ่มนับที่ 0) และ 4 external requirements ที่ไม่ซ้ำ ไม่รันปลั๊กอินและไม่คัดลอกไฟล์ส่วนตัวเข้า repository
- Opaque presets ไม่เข้า audio decoder, bytes เดิม, ตรวจ hash และ path เดิมหลังแก้ metadata/cache clear/reopen/vault switch
- Tests เดิมยังผ่าน: corrupted originals, Range resume, leases/TTL/LRU, preview ไม่ enqueue ต้นฉบับ, pinned files อยู่หลัง logout/cache clear/source หาย, traversal/symlink, approval/IDOR และ signed media

## ภาพและ responsive

Chrome headless กับ Vite `?preview=1`: Presets, Owner catalog และ editor ที่ 1440/1024/760/460 × 900 ไม่พบ JavaScript exception, document horizontal overflow หรือ editor ล้น viewport ตรวจภาพหลัง animation จบ รูปอยู่ใน `artifacts/ui/` (generated/กันจาก Git)

รันซ้ำด้วย `PLAYWRIGHT_MODULE_PATH=<path-to-playwright-core/index.mjs> node scripts/ui-smoke.mjs` ใช้ Chrome ในเครื่องได้โดยไม่ดาวน์โหลด browser ใหม่ Playwright เป็น test tool แยก ไม่ใช่ dependency ของแอป

เป็นข้อมูลจำลอง read-only/web rendering ไม่ใช่ native material/DAW drag จริง ยังไม่ได้ตรวจทุก combination ของ dark/light, 120% text และ OS accessibility

Benchmark development เดิม: 100,000 metadata/120 queries p50 31.01 ms, p95 77.29 ms, max 86.47 ms (`artifacts/search-benchmark-on-demand.json`) ไม่ใช่เสียงจริง 1 TB ไม่รวม Google/Supabase network latency หน้า Presets/Admin ใช้ persisted effective projection ลด SQL ต่อรายการ

## ต้องยืนยันกับบริการจริง

เชื่อม Supabase จริงแล้วเมื่อ 11 พฤศจิกายน 2026: `SampleVault-Dev` region `ap-southeast-1` ตรวจ Organization แผน Free ผ่าน Management API, backend `/health` ตอบ `ok:true, authConfigured:true` หลังเชื่อม PostgreSQL session pooler ด้วย `verify-full` + CA ทางการ ตรวจ migration ได้ 33 ตาราง/RLS 33 ตาราง ไม่มี table grant ให้ `anon`/`authenticated` และการเรียก `users` โดย publishable key ถูกปฏิเสธ HTTP 401

สร้าง/อ่านยืนยัน private bucket `samplevault-covers`: `public:false`, จำกัด 2 MiB, MIME `image/webp` บันทึกค่า backend 0600 และ URL/public key ในการตั้งค่า native แล้ว ไม่มี secret ส่งเข้า UI

Integration กับ Auth จริง: สร้างบัญชีทดสอบชั่วคราว ลงชื่อเข้ารับ ES256 JWT แล้ว `/v1/me` ตอบ 200 ส่วน dashboard/sources/assets/Drive connection ของ Admin ตอบ 403 ทั้งหมด ผู้ไม่ลงชื่อเข้าใช้และ JWT ที่แก้ไขตอบ 401 Catalog อ่านได้ 200 ลบบัญชีทดสอบและ rows ที่สร้างเองหลังตรวจ ผลแบบไม่มี token อยู่ใน `artifacts/cloud-real-validation.json`

Google Cloud: บัญชี `iamskybright@gmail.com`, โปรเจกต์ `samplevault-dev`, ผู้ใช้อนุญาตยอมรับนโยบายและสร้าง Web OAuth client “SampleVault Local Backend” callback ตรง backend สร้างสำเร็จ เปิด Drive API สถานะ Enabled แล้ว นำ client secret เข้า `.env` 0600 ผ่านหน้า loopback แบบครั้งเดียว เนื่องจาก native Save dialog ไม่เปิดให้ Save ตรวจหน้าตอบ “Google client imported” และ setup server ปิดแล้ว ไม่บันทึกใน browser password manager รีสตาร์ต backend ด้วย configuration จริงแล้ว

ตรวจหน้า Google Cloud จริงหลังบันทึก: Audience เป็น Testing และมี `iamskybright@gmail.com` เป็น test user หนึ่งบัญชี Data access บันทึกเฉพาะ `drive.file` และ `drive.readonly` แสดง “Data access changes saved” Client list แสดง Web application ชื่อที่กำหนด ปิดหน้าที่แสดง secret หลังนำเข้าแล้ว สคริปต์ตั้งค่า Python ผ่าน syntax check

บัญชีแอป Owner สร้าง/ลงชื่อเข้าใช้แล้ว รุ่นล่าสุดเปลี่ยนเป็น Google Login + role โดยไม่มี MFA แยก ยังไม่ให้สิทธิ์ Drive/แลก refresh token จึงยังไม่ได้อ่านคลังผู้ใช้หรือวัด upload/notification จริง

ยังไม่ได้ load-test ZIP 50 GiB/expanded 200 GiB บน Drive จริง ตัวเลขเป็นขอบเขตที่โค้ดบังคับ ไม่ใช่ผลทดสอบขนาดเต็ม

FL Studio/Ableton native drag/drop และ reopen project ยังต้องลองกับ UI จริงหลังเชื่อมคลัง เครื่องมือ native computer-use ของ session ก่อนหน้าตอบ pipe/host unavailable ไม่ถือว่า automatic tests เท่ากับ DAW ผ่าน

ขั้นตอนต่อไป: เปิด backend/แอป dev → Google Login → Owner role → Connect Drive → root ทดสอบ → ลองเสียง/.fst/ZIP ที่มีสิทธิ์ → ลากเข้า FL Studio/Ableton → save/ปิดแอป/cache clear/reopen project และตรวจไฟล์ยังอยู่

## SampleDrive ingestion (12 พฤศจิกายน 2026)

- ดึงหมวด Sample Packs 280 จาก API จริงหน้าแรกได้ 100 รายการ บันทึก Owner catalog แล้ว ตรวจ JSON/CSV ที่ `data/cloud/sampledrive/exports/` ตรงกัน 100 แถว/100 IDs ไม่มีหมวดอื่นปน
- ทดสอบ flow ด้วย HTTP Drive fixture: รับ ZIP แบบ stream, แตกเสียง/เอกสารโดยไม่รัน executable, upload, ตรวจ SHA-256/ขนาด/parent, ย้าย folder หลังครบ, สแกนเสียงเข้าคลัง และกู้กรณี process หยุดหลังย้าย folder โดยไม่อัปโหลดซ้ำ รวมการล้าง direct URL ที่หมดอายุแล้วกลับไปตามลิงก์ต้นทาง
- UI tests ผ่าน 28 รายการ และ production frontend build ผ่าน ตรวจหน้า Owner → SampleDrive ที่ 1440/760/460 px ไม่มี JavaScript error หรือ horizontal overflow; ภาพและผลอยู่ `artifacts/sampledrive/`
- ตรวจ `bsdtar` บน macOS กับ RAR fixture ของ libarchive อ่าน directory และส่ง `test.txt` ทาง stdout ได้ (20 bytes) การทดสอบ pipeline ถึง catalog ใช้ ZIP
- ตัวอย่างลิงก์จริง Wethesound Arabian Night ผ่าน Link99 continuation/countdown แล้วไป `paste.link99.bid` ซึ่งมี mirror ไปโฮสต์อื่น ยังไม่มีหลักฐานการรับแพ็กนี้และนำเข้า Drive จริงสำเร็จ ผู้ใช้ใส่ลิงก์ ZIP/RAR โดยตรงใน Retry ได้เมื่อโฮสต์ต้องเปิดเบราว์เซอร์/login/CAPTCHA
- ชุด server ทดสอบด้วย `cargo test -p samplevault-server -j 2 -- --test-threads=1`; การรันพร้อมกันก่อนหน้านี้พบ SQLite `database is locked` ใน test ของ Drive archive เดิม รัน test นั้นแยกและชุดเรียงลำดับผ่าน ทดสอบ live-host และ PostgreSQL แบบ opt-in แยกจากชุด local

อัปเดตก่อนหยุด build ตามคำสั่งผู้ใช้: ชุด server รอบล่าสุดมี 52 ผ่าน, 3 ไม่ผ่าน, 1 opt-in ถูกข้าม พบชื่อ series ของไฟล์ Drive ไม่อัปเดตตอน rename, ชื่อ pack ว่างหลังตัด wrapper ZIP, และ test query อ้างคอลัมน์ `samples.payload` ที่ไม่มี แก้ source ของทั้งสามจุดแล้ว แต่ยังไม่ compile/run tests หลังการแก้รอบนี้ตามคำสั่งหยุด build ล้าง `target` ด้วย `cargo clean` (57,789 files / 21.6 GiB ตามรายงาน Cargo), ลบ `dist`, Vite cache และ TypeScript build info แล้ว หยุด backend/dev server เพื่อไม่ให้สร้าง cache กลับอัตโนมัติ เก็บ source, `.env`, data และ JSON/CSV ของ SampleDrive ไว้

อัปเดตหลังผู้ใช้อนุญาตให้รันต่อ (12 พฤศจิกายน 2026): แก้ volume identity ให้เก็บเลข `Vol. 2` และแยก volume ออกจากกลุ่มหลัก, แก้ test ตัวกรองให้ใช้ public pack ID ผ่าน `/v1/catalog` แทน Drive identity ภายใน และลบ field `pack_product` ที่ประกาศซ้ำใน native sync แล้ว ชุด library ผ่าน 29 tests, server ผ่าน 55 tests (ข้าม live-host และ PostgreSQL opt-in), UI ผ่าน 28 tests; รวม local tests ที่ผ่าน 112 รายการ TypeScript check และ native dev compile ผ่าน ตั้ง `[profile.dev]`/`[profile.test]` ให้ `debug=0`, `incremental=false` และจำกัด compiler 2 งาน รัน backend, Vite และ SampleVault native dev แล้ว Native log ยืนยัน navigation ไป `http://127.0.0.1:1420` เสร็จและ backend health ตอบ OK ตัวควบคุม native UI ไม่พบ dev executable ใน app inventory จึงยังไม่ได้ยืนยันหน้าจอ native ผ่านเครื่องมือ ขนาด target หลังเปิดแอปประมาณ 2.5 GiB; ไม่ได้สร้าง app bundle/DMG

12 พฤศจิกายน 2026 — แก้ปัญหาจากภาพหน้าจอจริง: `list_packs` ใช้ `GROUP BY id` ซึ่ง SQLite เลือก `samples.id` แทน alias ของ pack ID ทำให้การ์ดละหนึ่งเสียงแม้ใช้ pack ID เดียวกัน เปลี่ยน alias เป็น `pack_identity`/`pack_name` และย้าย SQL ไป `PACK_LIST_SQL` ที่ทดสอบได้โดยตรง เพิ่ม regression สร้าง 3 เสียงในแพ็กเดียวแล้วต้องได้ 1 แพ็ก/3 เสียง ตรวจฐานข้อมูล native จริงก่อนรวมชุดย่อยได้ 72 กลุ่ม; Vocal Drops อยู่กลุ่มเดียว 57 เสียง เพิ่มการปรับ metadata เดิมแบบ transaction ละ 100 รายการ พร้อม aliases และ catalog events โดยไม่แตะ sample ID/vault path และแปลง placeholders ของ SQLx Any เป็นเลข `$n` เพื่อรองรับ PostgreSQL จริง

12 พฤศจิกายน 2026 — จัดการแพ็กและ Drive browser: เพิ่ม migration 008 `pack_lifecycle` พร้อม RLS, Owner APIs สำหรับรายการแพ็ก/lifecycle และ browse Drive แบบ pagination; UI แก้ชื่อ หมวดหมู่ แท็ก คืนชื่อ Drive ซ่อน/เผยแพร่ ลบพร้อมยืนยัน กู้คืน สแกนใหม่ และเลือกโฟลเดอร์จาก Drive ได้ ใช้ change feed และ unique jobs เดิมทุก 30 วินาที แสดงสถานะจากงาน archive/index และแหล่งที่สแกน ลบแล้วคงสถานะผ่านรอบสแกนและการย้าย canonical ID Native เก็บไฟล์ DAW แต่ซ่อนรายการเมื่อได้รับ `hiddenByOwner` และ upsert คืนรายการได้

ทดสอบ backend 59 ผ่าน / live-host ข้าม 1, PostgreSQL opt-in ข้าม 1; เพิ่ม lifecycle customer rejection/delete/rescan/restore และ Drive browse fixture จริงผ่าน API รวม validation folder ID หลังแก้ alias lifecycle รัน lifecycle regression ผ่านซ้ำ Library cloud+layout 20 ผ่าน, UI 29 ผ่าน, TypeScript และ native check ผ่าน Chrome headless preview ที่ 1440/1024/760/460 px ไม่พบ page error หรือ editor overflow เพิ่มแก้ synthetic subfolder IDs ให้มี group folder ด้วย เพื่อไม่ให้โฟลเดอร์ Drums ของแพ็กคนละผู้ผลิตชนกันใน ZIP เดียวกัน ชุด multi-pack extraction ผ่านหลังแก้

12 พฤศจิกายน 2026 — เปลี่ยนการลบแพ็กเป็นการลบออกจาก SampleVault ถาวรตามคำสั่งผู้ใช้: `POST /v1/admin/pack-management/{id}` action `delete` ลบแถว packs/samples/presets/source_assets/asset_registry/asset_metadata/overrides/cover links/licenses ใน transaction เดียว ยิง catalog remove events ทุกเสียงเพื่อให้ลูกค้าเห็นรายการหายแบบ realtime คง `pack_lifecycle='deleted'` และ `pack_source_exclusions` ไว้เพื่อบล็อกการนำกลับเข้ามาจาก Drive rescan โดยไม่แตะไฟล์ใน Google Drive; `restore` ใช้ได้เฉพาะแพ็กที่ยังมีแถวอยู่ (แพ็กที่ถูกลบถาวรตอบ 404) UI เพิ่ม checkbox เลือกหลายแพ็ก/เลือกทั้งหมดตามตัวกรอง พร้อมกล่องยืนยันแสดงจำนวนแพ็ก เสียง และรายชื่อ Server tests ผ่าน 59 รายการ (เขียน regression `owner_pack_delete_purges_catalog_and_blocks_drive_reimport` แทนชุด lifecycle เดิม), UI tests ผ่าน 29, TypeScript ผ่าน

การทดสอบ browse/change feed ใช้ local HTTP Drive fixture; ยังไม่ได้เพิ่ม ZIP/โฟลเดอร์ทดสอบใหม่ในบัญชี Drive จริงเพื่อวัด end-to-end latency 30 วินาที ไม่ถือว่าผลทดสอบ preview เป็นการยืนยัน native UI หรือ Drive write จริง ไม่มี release bundle/DMG

เพิ่ม `pack_source_exclusions` (RLS) จำ root/file ID ของแพ็กที่ลบ ป้องกัน source เดิมกลับเข้าเมื่อ rename/new version; คืนสถานะเมื่อ restore และโอน exclusion เมื่อ canonical alias เปลี่ยน ใช้เงื่อนไขไม่หยุดทั้ง ZIP หากยังมีแพ็กอื่นในต้นฉบับเดียวกันที่ไม่ได้ลบ Lifecycle regression หลังเพิ่ม exclusion ผ่าน เปิด native dev รุ่นใหม่ navigation Finished แล้ว backend health OK ขนาด target ประมาณ 3.7 GiB พื้นที่ว่างประมาณ 9 GiB

12 พฤศจิกายน 2026 — Owner UI v2 / Prompt / ZIP 404: พบ backend เก่าเริ่ม 11:39 ก่อนเพิ่ม route archive inspector 13:11 รีสตาร์ตจาก source ล่าสุดแล้ว health ส่ง apiRevision owner-ui-v2 พร้อม capabilities; ZIP route แบบไม่ลงชื่อเข้าใช้ตอบ 401 แทน 404 เพิ่ม /v1/capabilities และ desktop startup warning เมื่อ backend เก่า Archive inspector แยก error จาก empty, สถิติไม่ทราบค่าเป็น —, รักษาข้อมูลเดิมเมื่อรีเฟรชผิดพลาด และใช้ revision guard กัน response เก่าข้ามแหล่งเสียง

แยกเมนูผู้ดูแลด้านซ้าย (หน้าจอแคบเป็นแถบเลื่อนด้านบน) พร้อม Overview/Drive/แพ็ก/เสียง/งานนำเข้า/ปกและรวมแพ็ก คงระบบ bulk delete/restore เดิม ใช้แถวแพ็กกระชับและ Sheet แก้ไข เลือก Drive ผ่าน Sheet พร้อมทางลัดแหล่งเดิม ปรับ shared button/card/field/table styles, icon feedback, reduced motion และบรรจุ Prompt Regular/Medium/SemiBold/Bold + OFL ใน public/fonts/prompt ใช้ออฟไลน์ผ่าน font-src self

TypeScript ผ่าน UI 35 tests ผ่าน รวม failure 404 ต้องไม่บอกว่าไม่มี ZIP; backend regression owner_ui_capabilities_and_archive_routes_are_available ผ่าน (capabilities public, route anonymous 401, Owner แหล่งทดสอบตอบรายการว่างสำเร็จ 200) Chrome headless preview sources/packs/assets ที่ 1440×900,1280×800,1024×700,460×800 ไม่มี document/content horizontal overflow หรือ JS error ยืนยัน document.fonts.check Prompt ผ่าน และตรวจ Drive picker bounds ผล/ภาพ artifacts/owner-v2 เป็น preview ไม่ใช่ native screenshot หรือการยืนยัน ZIP ของผู้ใช้จริง ภาพหน้าจอแพ็ก 1440 ตรวจด้วยสายตาแล้ว ไม่มี release bundle/installer

12 พฤศจิกายน 2026 — ชี้แจง Remote ZIP และ alerts: ตรวจ backend configured state ผ่าน --zip-report ได้ `R9-CLOUD: mode=index, enabled=true` จริง ไม่เปลี่ยนโหมดผู้ใช้ เพิ่ม zipMode/active ใน archive job API เพื่อแยกประวัติ extraction ออกจากงานปัจจุบัน ซ่อน resume/retry ของคิวเดิมที่ไม่ได้ใช้ extract-drive และแสดงข้อความไทยว่าข้อผิดพลาดสร้างโฟลเดอร์เป็นงานเดิม เพิ่ม Alert component, success/failure transition notifications แบบไม่ซ้ำทุก poll และแจ้ง offline/reconnected แบบตรวจการเปลี่ยนสถานะ คง progress/history เดิมไว้ ไม่ resume งานและไม่ลบ output Drive

UI tests 36 ผ่าน (รวม Remote ZIP ต้องไม่แสดงปุ่มทำต่อของ legacy extraction); backend root_pause_and_legacy_zip_switch_cannot_leave_drive_writes_running ผ่าน ยืนยัน worker ไม่เขียน Drive ต่อเมื่อปิดโหมด extraction Backend ล่าสุดเปิดแล้ว
