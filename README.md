# R9 CLOUD

แอป macOS แอปเดียวสำหรับค้นหา/ฟัง sample จากคลัง Google Drive ที่ Owner จัดการ แล้วรับต้นฉบับอัตโนมัติเฉพาะเสียงที่นำไปใช้ใน DAW เขียนด้วย **Rust + Tauri 2 + React** พร้อม native macOS Glass, component จาก GlassyUI, ไทย/อังกฤษ และ Owner Console ภายในแอป

รุ่นนี้เน้นความเสถียรของคลังเสียงและการส่งไฟล์: ไม่มีหน้าร้าน/Stripe, Creative, Stacks, Layer, AI หรือการเชื่อม Drive ส่วนตัวของลูกค้า ไม่ต้องติดตั้งปลั๊กอิน DAW

## ติดตั้งแอป

ได้เวอร์ชันล่าสุดจาก [GitHub Releases](https://github.com/DEVSKB666/R9-CLOUD/releases) ด้วยคำสั่งเดียว หลังติดตั้งแอปจะอัปเดตตัวเอง

**macOS** (Terminal, ใช้ได้ทั้ง Apple Silicon และ Intel):

```
curl -fsSL https://raw.githubusercontent.com/DEVSKB666/R9-CLOUD/main/scripts/install-mac.sh | bash
```

**Windows** (PowerShell):

```
irm https://raw.githubusercontent.com/DEVSKB666/R9-CLOUD/main/scripts/install-windows.ps1 | iex
```

แอปบน Mac ไม่ได้เซ็นกับ Apple: สคริปต์ดาวน์โหลดด้วย curl และลบป้ายกักกันให้ จึงเปิดได้ทันที
ถ้าดาวน์โหลด `.dmg` จากเบราว์เซอร์เอง ให้รัน `xattr -dr com.apple.quarantine "/Applications/R9-CLOUD.app"` หนึ่งครั้ง
ตั้งค่า `R9_CHANNEL=stable` (Mac) หรือ `$env:R9_CHANNEL = "stable"` (Windows) ก่อนรัน เพื่อเอาเฉพาะเวอร์ชัน Stable

## เริ่มใช้ในเครื่อง

ต้องมี macOS 13+, Rust/Cargo, Xcode Command Line Tools และ Node 22+

```sh
npm ci
npm run desktop
```

เปิดแอปได้โดยไม่มี backend: มีเสียงสังเคราะห์ต้นฉบับ 24 เสียงสำหรับทดลองพรีวิว/เตรียมไฟล์/ลากเข้า DAW ใช้ Space เล่น/หยุด และ ⌘K ค้นหา ปุ่มจุดสามจุดของแต่ละเสียงมี “เตรียมไฟล์ต้นฉบับ”, ส่งออก และแสดงใน Finder

```sh
# Backend สำหรับ Owner และคลังกลาง
npm run cloud:setup
npm run cloud:check
npm run server
```

กด **เข้าสู่ระบบด้วย Google** แอปรับ public Auth config จาก backend ให้อัตโนมัติ ส่วน **ตั้งค่า → การเชื่อมต่อ** แสดงเฉพาะ Owner ผู้ใช้ใหม่มีสถานะรออนุมัติ Owner อนุมัติได้ที่ Owner Console → ผู้ใช้งาน

ดู [การตั้งค่าคลาวด์](docs/SETUP.md), [โครงสร้างและขอบเขตสิทธิ์](docs/ARCHITECTURE.md), [หลักฐานการศึกษา](docs/RESEARCH.md), [ผลตรวจและการลองกับ DAW](docs/VALIDATION.md)

## UI ใหม่และ preview

หน้าแรกเป็นคลังเสียง: แถวแพ็กด้านบน ตาราง waveform ที่แสดงเฉพาะแถวใกล้หน้าจอ และ player ลอยด้านล่าง ใช้โทนชมพูแดง พร้อม inspector, filters, เมนูเสียง และหน้าตั้งค่าในรูปแบบเดียวกัน หน้าต่างปรับจาก sidebar เต็มเป็น rail และ Companion ตามขนาด ตั้งค่า dark/light/system, ภาษา, ความหนาแน่น, ตัวอักษร 90–120%, ลด motion และลดความโปร่งใสได้

macOS 26+ ใช้ native Liquid Glass พร้อม fallback เป็น vibrancy สำหรับ macOS รุ่นก่อน และพื้นทึบเมื่อเลือก Reduce transparency รายละเอียดและรายการตรวจภาพอยู่ใน [UI redesign](docs/UI-REDESIGN.md)

```sh
npm run dev
```

เปิด [UI preview](http://127.0.0.1:1420/?preview=1) เพื่อดูข้อมูลจำลองโดยไม่เชื่อม cloud เพิ่ม `&state=empty`, `&state=loading`, `&state=error` หรือ `&account=guest`, `&account=customer` เพื่อดูสถานะต่าง ๆ การตั้งค่าและ favorites ใน preview เก็บชั่วคราว ไม่มีการเล่นเสียงจริงหรือ native drag โหมดนี้เปิดเฉพาะ Vite development ใน browser และไม่ทำงานในแอป Tauri

## การจัดโฟลเดอร์

```text
R9CLUB-STORE/                 ← ตั้งเป็น primary root
  FUNKY_NIGHT MUSIC/         ← Pack
    Drums/kick_136.wav       ← เสียง + หมวดจากเส้นทาง
    Bass/bass_Cmin.wav
  RONGLAAB/                 ← อีก Pack
  loose_loop.wav            ← Pack ชื่อ root
  Master.fst                ← หน้า Presets
  cover.jpg                 ← ปกแพ็กอัตโนมัติ
  pack.zip                  ← เลือก index หรือแตกกลับ Drive ต่อ root
  project.flp               ← แสดงเป็นไฟล์อื่นในหน้า Owner
Extra-Library/              ← เพิ่มอีก root ที่เป็นอิสระได้
```

Owner เพิ่ม/หยุด/สแกนใหม่/เปลี่ยน primary/นำแหล่งออกได้ ลูกค้าไม่มีคำสั่งเพิ่มโฟลเดอร์ เมื่อพบเสียง แอปจะแสดง metadata และสถานะรอวิเคราะห์ก่อน ผ่าน Changes API และ SSE การกดฟังจึงอ่านข้อมูลบางส่วนจาก Drive เพื่อสร้างพรีวิว ส่วนต้นฉบับเต็มจะรับเฉพาะเสียงที่ลาก/Prepare/Export ไม่โหลดทั้งแพ็กลง Mac

## การลากและพื้นที่จัดเก็บ

- ฟัง: รับพรีวิว mono 16 kHz สูงสุด 12 วินาที ลงแคชแอป 4 GB; backend เก็บพรีวิวไม่เกิน 256 MB และไม่บันทึกต้นฉบับเต็มขณะฟัง
- ลาก: รับต้นฉบับเฉพาะเสียงนั้นครั้งละไฟล์ ต่อการดาวน์โหลดที่สะดุด ตรวจ SHA-256 แล้ว pin ไฟล์ใน `~/Music/R9 CLOUD/Library` ส่วน staging ของ backend จำกัด 2 GB และล้างเมื่อไม่ได้ใช้งานเกิน 15 นาที
- ถ้าปล่อยเมาส์ก่อนรับไฟล์เสร็จ จะแจ้ง “พร้อมแล้ว” ให้ลากครั้งถัดไป ไม่สร้างการลากใหม่เองหลังปล่อยเมาส์
- เสียงที่ pin แล้วไม่หายเมื่อปิดแอป ออกจากบัญชี เน็ตหลุด เปลี่ยนชื่อแพ็ก หรือล้างแคชพรีวิว แอปไม่มีระบบลบไฟล์ DAW อัตโนมัติ
- เปลี่ยนพื้นที่สำหรับไฟล์ใหม่ไป external drive ได้ ไฟล์เก่าอยู่ที่เดิม ต้องต่อ drive เดิมเมื่อต้องใช้ไฟล์นั้น
- เก็บพื้นที่ว่างเริ่มต้น 10 GB การย้ายโปรเจกต์ไปอีกเครื่องยังต้องใช้คำสั่งรวมไฟล์ของ DAW เช่น Ableton Collect All and Save

การลากเข้า DAW ใช้ **ไฟล์จริงในเครื่อง** จึงต้องรอการรับไฟล์ครั้งแรกตามขนาดเสียงและเครือข่าย ไม่สามารถรับประกันการลากต้นฉบับจากคลาวด์แบบไม่มีเวลาโหลดได้

## ตรวจงาน

```sh
npm run check
npm run test:ui
CARGO_BUILD_JOBS=2 npm test
cargo fmt --all --check
```

ยังไม่แพ็กแอปใหม่ตามคำสั่งผู้ใช้ ล้าง `target/release` และ incremental เก่าแล้ว ตัวติดตั้งเก่าจึงถูกลบด้วย ผลตรวจปัจจุบันอ้างอิง source และ tests การแจกสาธารณะยังต้องตั้ง Apple signing/notarization ของ Owner

เชื่อม Supabase และ Drive ของ Owner จริงแล้ว ตรวจการสแกน source samples และพรีวิวจริงได้ ยังต้องตรวจ end-to-end กับ DAW และแพ็กขนาดใหญ่เพิ่มเติม การทดสอบ FL Studio/Ableton ล่าสุดทำไม่ได้เพราะเครื่องมือควบคุมหน้าจอของ session ไม่พร้อมใช้งาน รายละเอียดแยกไว้ในผลตรวจ

รายละเอียดนโยบายไฟล์: [On-demand media](docs/ON-DEMAND.md) และ [ผลตรวจ runtime ของ Splice](docs/SPLICE-RUNTIME.md) คำสั่ง `npm run desktop` จำกัด compiler 2 งานและปิด incremental เพื่อลดการสะสม build cache


## ZIP, หมวดหมู่, ปก และ Presets

### นำ Sample Packs จาก SampleDrive เข้า Drive

เปิด **ผู้ดูแลระบบ → SampleDrive → ดึงแพ็กล่าสุด** เพื่อดึงหมวด Sample Packs (280) ครั้งละ 100 โพสต์ กด **ดึงแพ็กเพิ่ม** เพื่อไปหน้าถัดไป หรือ **นำเข้า JSON จากสคริปต์** เพื่อใช้ `sampledrive_packs.json` จากสคริปต์เดิม รายการจะอัปเดตตาม post ID และไม่นำหมวด Plugins/Tutorials/Templates เข้า flow นี้ ส่งออกหน้าที่แสดงเป็น JSON/CSV ได้

เลือก **นำเข้า Drive** ที่แพ็ก เลือกโฟลเดอร์ Drive ที่เปิดใช้งาน แล้วกด **เริ่มนำเข้า** Backend ตาม HTTP/meta refresh/JavaScript แบบ literal และฟอร์ม continuation ของ Link99 ที่ไม่ต้องใช้ CAPTCHA รวม cookies และ countdown รองรับโฮสต์ที่ส่งชื่อไฟล์ ZIP/RAR ใน `Content-Disposition` แม้ MIME จะระบุเป็น `text/plain`; ยืนยันชนิดไฟล์จาก ZIP/RAR magic จริงก่อนแตกไฟล์ หากโฮสต์ต้องใช้เบราว์เซอร์/login/CAPTCHA ให้เปิดหน้าต้นทางตามปกติ แล้วใส่ **ลิงก์ไฟล์ ZIP/RAR สาธารณะโดยตรง** เพื่อ retry ห้ามใช้ลิงก์หน้าดาวน์โหลดที่ต้องพึ่ง session การดึงรายชื่อสำเร็จไม่ได้หมายความว่าทุกโฮสต์ปล่อยไฟล์ให้ดาวน์โหลดอัตโนมัติBackend ต้องมี `bsdtar` (macOS มี `/usr/bin/bsdtar`; Debian/Ubuntu ติดตั้ง `libarchive-tools`) งานเลือกแพ็กดาวน์โหลด archive ชั่วคราวสูงสุด 2 GiB แตกเฉพาะเสียง/preset/ปก/เอกสารประกอบ ไม่รันไฟล์ในแพ็ก จำกัด 20,000 entries, 1 GiB ต่อไฟล์ และรวมหลังแตก 20 GiB ใช้ archive และไฟล์สมาชิกทีละไฟล์บนดิสก์ โดยเหลือพื้นที่ว่างอย่างน้อย 512 MiB

ไฟล์ขึ้น Drive เป็นโฟลเดอร์ staging นอก watched root ตรวจขนาด/SHA-256 และตำแหน่งก่อนย้ายโฟลเดอร์ที่ครบแล้วเข้า root ตัวสแกนเดิมจะประกาศเสียงผ่าน catalog/delta เช่นเดียวกับไฟล์ Drive อื่น ลูกค้าไม่เห็นลิงก์ต้นทาง นำเข้าได้ทีละงานและตรวจสิทธิ์ Owner ทุก endpoint; กด cancel/retry ได้ งาน retry ใช้ Drive IDs เดิมและตรวจไฟล์ที่มีแล้ว ไม่อัปโหลดไฟล์ที่ตรวจผ่านซ้ำ แต่ดาวน์โหลด archive ใหม่ การยกเลิก/ล้มเหลวเก็บ staging บน Drive ไว้สำหรับ retry และล้างไฟล์ชั่วคราวบน backend

ใช้คำสั่งฝั่ง backend เพื่อดึงหนึ่งหน้าลงฐานข้อมูล Owner และส่งออก JSON/CSV ของทุกรายการที่สะสมไว้ได้:

```sh
npm run sampledrive:sync          # หน้า 1 — 100 แพ็กล่าสุด
npm run sampledrive:sync -- 2     # สะสมหน้า 2 เพิ่ม
```

ไฟล์อยู่ใน `$CLOUD_DATA_DIR/sampledrive/exports/sampledrive_packs.json` และ `.csv` (ค่าเริ่มต้น `data/cloud/...`) คำสั่งนี้รับ config จาก `.env` เช่น backend เดิม การดาวน์โหลดเสียงเริ่มจากแพ็กที่ Owner เลือกในแอป

Owner เลือก ZIP `off`, `index` หรือ `extract-drive` ต่อ root ได้ โหมดแตกกลับ Drive รองรับ ZIP/ZIP64 สูงสุด 50 GiB ส่งทีละ 8 MiB จาก RAM มี manifest/pause/resume/retry และตรวจ checksum ก่อนเผยแพร่ รักษาต้นฉบับและเก็บปลายทางใน `R9 CLOUD Extracted`

หน้า Owner → จัดการคลัง แก้ข้อมูลทีละไฟล์/หลายไฟล์ สร้างหมวด เลือกปกรายไฟล์หรือทั้งแพ็ก และ reset รายช่องได้ ค่าที่เลือกเองคงอยู่ข้าม sync/content version ปกอยู่ใน private Supabase Storage

หน้า Presets ใช้ .fst เดิม อ่าน mixer FX/version/requirements โดยไม่รันปลั๊กอิน รับเฉพาะ preset ที่เลือกเข้า permanent vault ไม่มีพรีวิวเสียงของ .fst ดูขอบเขตและขั้นตอนใน [SETUP](docs/SETUP.md) และ [ผลตรวจ](docs/VALIDATION.md)

## ชื่อแพ็ก โฟลเดอร์ย่อย และปกอัตโนมัติ

แพ็กใช้ชื่อเต็มของโฟลเดอร์หรือ ZIP บน Drive (ตัดนามสกุล archive และจัดช่องว่างเท่านั้น) โฟลเดอร์ย่อยใน ZIP เดียวกันอยู่ในแพ็กเดียวและเข้าได้ผ่านแท็บ/เส้นทางย้อนกลับ ส่วน ZIP ที่เป็น bundle หลายแพ็กจริงยังแยกตามโครงสร้าง การแก้ข้อมูลเก่าทำผ่านคิวทะเบียนแพ็กและ delta โดยไม่เปลี่ยน sample ID หรือไฟล์ DAW ถ้ารายการเดียวกันมีชื่อแสดงเก่าค้าง Native จะรวมด้วย pack ID เพียงครั้งเดียว

**ผู้ดูแลระบบ → จัดการคลัง → ค้นปกแพ็กอัตโนมัติ** รองรับ Google Images ผ่าน [Serper](https://serper.dev/) ใส่ API key ในช่องรหัสผ่านของแอป หรือกำหนด `SERPER_API_KEY` ฝั่ง backend คีย์ที่ตั้งผ่านแอปเก็บแบบเข้ารหัสและไม่ส่งกลับ UI ระบบค้นไม่เกิน 25 แพ็กต่อวัน เลือกเฉพาะผลที่ตรงชื่อเต็ม เก็บปก WebP ใน private cover storage พร้อม URL อ้างอิง และพักการค้นที่ไม่สำเร็จ 7 วัน

ลำดับปกคือ Owner เลือกเอง → รูปจากโฟลเดอร์ Drive → ผลค้น Google หากโฟลเดอร์มีรูปที่กำลังประมวลผลจะรอรูปนั้น ไม่ใช้ Google แทน และไม่แก้ไฟล์ภาพต้นฉบับ Google image search ยังไม่ทำงานจนกว่าจะใส่ key ของ Serper; การเชื่อม Google Drive เดิมไม่ใช่ key สำหรับบริการค้นรูป

### จัดการแพ็กและเลือกโฟลเดอร์ Drive

ผู้ดูแลระบบ → จัดการคลัง → จัดการแพ็กเสียง รองรับค้นหา/กรองสถานะ แก้ชื่อแสดง หมวดหมู่และแท็ก คืนชื่อ Drive ซ่อน/เผยแพร่ และลบออกจาก R9 CLOUD ได้ทีละแพ็กหรือเลือกหลายแพ็กพร้อมกัน การลบเอาแพ็ก เสียง พรีเซ็ต และเมทาดาทาออกจากฐานข้อมูลของแอปทันทีและแจ้งทุกเครื่องแบบ realtime ผ่าน catalog events โดยไม่ย้ายหรือลบไฟล์ใน Drive ต้นฉบับ และรอบสแกนจะไม่นำแพ็กที่ลบกลับเข้ามาใหม่ ไฟล์ที่ลูกค้าดาวน์โหลดไว้สำหรับ DAW ยังคงอยู่ ชื่อที่แก้เป็นชื่อในแอปเท่านั้น ปกเลือกได้ผ่านตัวแก้ไขรายการเสียงโดยเลือกขอบเขตทั้งแพ็ก

หน้าแหล่งเสียง → เพิ่มแหล่งเสียง → เปิดดูโฟลเดอร์ Google Drive แสดงรายการจากบัญชีที่เชื่อม พร้อมสถานะนำเข้าจากทะเบียนงาน เลือกโฟลเดอร์แล้วตรวจชื่อและโหมด ZIP ก่อนบันทึก ใช้ปุ่มสแกน/ลองใหม่ในแหล่งที่ตั้งไว้ได้ การค้นหาเป็นการค้นภายในโฟลเดอร์ปัจจุบัน ลิงก์/ID เดิมยังใช้ได้ รวมถึงโฟลเดอร์ที่แชร์ซึ่งบัญชีมีสิทธิ์เข้าถึง

แหล่งที่เปิดใช้งานติดตามโฟลเดอร์ย่อยผ่าน Drive change feed ทุก 30 วินาทีขณะ backend ออนไลน์ เปิด/ปิดอัตโนมัติรายแหล่งได้ งาน ZIP เดิมใช้ file ID + content version และ unique job identity เพื่อกันงานซ้ำ การนำเข้าเสร็จขึ้นกับขนาดและคิว ไม่ใช่ทุกไฟล์จะพร้อมใช้ใน 30 วินาที
