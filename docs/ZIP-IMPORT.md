# ZIP หลายแพ็กและการจัดหมวด

รอบนี้ใช้ Rust และ `rawzip 0.5.2` (MIT) อ่านสารบัญ ZIP/ZIP64 ก่อน ไม่ดาวน์โหลด ZIP ทั้งไฟล์ลงคลัง Mac เพื่อแสดงรายการ มีสองเส้นทางที่ใช้การแบ่งแพ็กชุดเดียวกัน:

- **Index:** สร้างแพ็กเสมือนตามโฟลเดอร์เดิม ฟัง/รับต้นฉบับทีละ entry ผ่าน Range ตรวจ local header เทียบกับ central metadata ก่อนใช้ และตรวจ CRC/ขนาดเต็มตอนรับต้นฉบับ
- **Extract to Drive:** แตกเป็น stream ลงโฟลเดอร์ app-owned บน Drive ตาม path เดิม ไม่ทำชื่อไฟล์ซ้ำให้ชนกัน เก็บ CRC/SHA และ resumable session เช่นเดิม

## ขอบเขตแพ็ก

ตัวอย่าง `Bundle/Producer A/AS Past 1/Drums/kick.wav` และ `Bundle/Producer B/AS Past 1/Drums/kick.wav` มีแพ็กแยก แม้ชื่อแสดงผลเท่ากัน ID ผูกกับ root, ZIP file ID และ relative pack folder; ชื่อคน/ชื่อ ZIP อย่างเดียวไม่ใช่เงื่อนไขรวมแพ็ก

โฟลเดอร์ Drums/Bass/Loops/One-shots, format folders และ preset Chains เป็นเนื้อหาภายในแพ็ก โฟลเดอร์ wrapper เดี่ยวจะถูกไล่ผ่านไปยังขอบเขตที่มีเนื้อหา ไม่เอา cover/readme มาเป็นแพ็กใหม่ และไม่อนุมานชื่อผู้สร้างจากโฟลเดอร์ `Producer A` เก็บเป็นที่มาของ path เท่านั้น

ถ้ามีเพียงไฟล์แบน ๆ ไม่มีขอบเขต หรือมี genre folders หลายชุดที่อาจเป็นคนละแพ็ก จะแสดง `needsReview` กรณี genre folders แยกเป็น candidate ตาม path และรอตรวจ ไม่รวมตามคำว่า House/Techno เอง ชื่อไฟล์อย่าง `alice_kick` กับ `bob_kick` ไม่เพียงพอให้แบ่งคนละผู้สร้าง

โครงสร้างทุกแบบไม่สามารถพิสูจน์ขอบเขตจริงได้จากชื่อเพียงอย่างเดียว กรณีไม่ชัดเจนต้องตรวจแหล่งข้อมูล/จัดโครงสร้างต้นทางให้ชัดเจน ไม่มีการอ้างความแม่นยำ 100%

## หมวดหมู่

`taxonomy::classify` ตรวจ whole words, CamelCase และชื่อโฟลเดอร์ที่ระบุชัด ใช้ subgenre ที่เจาะจงกว่า parent เช่น Tech House อยู่เหนือ House; ถ้าพบ House กับ Trap ขัดกันจะคืน Unclassified พร้อมหลักฐาน ไม่ใช้ substring ที่ทำให้ Household เป็น House หรือ Popcorn เป็น Pop และไม่ติด genre จากเสียง kick ตัวเดียว

Owner มีตัวกรอง **รอตรวจสอบ** และแผงแสดงหลักฐาน/entry path ใน editor ค่าที่ Owner แก้เองอยู่เหนือ auto projection และมี audit เช่นเดิม รุ่นนี้เป็น metadata classification; ยังไม่มีการเปิดใช้โมเดล ML เดา genre จากเสียงโดยอัตโนมัติ

## วิธีเชื่อมกับ importer อื่น

ผู้พัฒนา importer (รวม SampleDrive ที่กำลังทำในอีกหน้าต่าง) ใช้ API กลางเหล่านี้ได้:

- `samplevault_library::archive::directory(reader, size, max_expanded)` คืน `ArchiveEntry` จาก central directory เท่านั้น
- `archive::data_start(reader, entry, size)` ตรวจ local path/flags/method/CRC/ขนาดกับ central ก่อนอ่าน entry; รับ legacy manifest offsets ได้
- `pack_layout::Layout::detect(archive_title, paths)` และ `layout.group(entry_path)` คืนขอบเขตแพ็ก พร้อม `basis/needsReview`
- `taxonomy::classify(relative_path)` คืน genre/instrument แบบระบุ evidence/status ไม่ใช่ probability ที่ผ่าน calibration
- `drive_extract::pack_node_id(root, zip, relative_folder)` รักษา identity ระหว่าง index/extract

หาก importer อื่นแตก ZIP แล้วเพิ่มทุกไฟล์ใต้โฟลเดอร์แพ็กเดียว ต้องใช้ layout ก่อนจัดสมาชิก มิฉะนั้น wrapper ของ importer จะยังกลบขอบเขตแพ็กภายใน ส่วนนี้ไม่แก้ทับไฟล์ SampleDrive ของอีกหน้าต่าง

Reprojection ใช้ catalog revision 3, layout cache v2 และ ZIP index marker v3 ทำ metadata ของ ZIP เดิมใหม่ครั้งเดียว รักษา sample/content identity, logical overrides และไฟล์ DAW ที่ pin ไว้ ไม่ย้ายไฟล์ต้นฉบับบน Drive

## เครื่องมือที่ศึกษา

| โครงการ | นำมาใช้ / ข้อจำกัด |
|---|---|
| [rawzip](https://github.com/nickbabcock/rawzip) | ใช้ dependency Rust MIT สำหรับ central-directory/ZIP64 parsing; ตรวจ paths, limits, local headers และ CRC เพิ่มในโปรเจกต์นี้ |
| [remote-zip](https://github.com/gyng/remote-zip) | ศึกษา tail → central directory → selected Range; ไม่ดึง sample หรือคัดลอกโปรแกรมมาใส่แอป |
| [netzip](https://github.com/sysrqmagician/netzip) | ศึกษาการอ่าน remote ZIP แบบ Rust; ไม่เพิ่ม runtime/CLI แยก |
| [Essentia models](https://essentia.upf.edu/models.html) | มี genre/style classifiers แต่โมเดล MTG ระบุ CC BY-NC-SA 4.0 / proprietary option จึงยังไม่นำ weights มาใส่แอปนี้ |
| [LAION CLAP](https://github.com/LAION-AI/CLAP) | ศึกษา audio-text embeddings สำหรับ suggestion ในอนาคต ต้องตรวจ checkpoint และประเมินกับ sample สั้นก่อนเปิดใช้ ไม่ถือ similarity score เป็นความแม่นยำ |
| [AudioCommons extractor](https://github.com/AudioCommons/ac-audio-extractor) | ศึกษาการวิเคราะห์เสียงสั้น ไม่เพิ่ม Python/Essentia runtime ในแอป |

## หลักฐานความเร็ว

`cargo run -p samplevault-library --example zip_index_benchmark` สร้าง ZIP จำลอง 1,000 ไฟล์ แบบ Stored, Range pages 64 KiB และ cache 4 pages:

| วิธีสร้างรายการ | จำนวน Range จำลอง | bytes ที่รับ |
|---|---:|---:|
| เดิม: เปิด header ทุก member | 1,003 | 65,671,802 |
| ใหม่: central directory เท่านั้น | 3 | 135,802 |

ผลอยู่ `artifacts/zip-index-benchmark.json` ไม่ใช่การวัด bandwidth Google Drive หรือเวลารับงานครบทั้ง pipeline การแตกกลับ Drive ยังขึ้นกับเครือข่ายและการอัปโหลดแต่ละไฟล์ CPU/หน่วยความจำยังจำกัดเป็นสอง streams และแคช Range สูงสุด 4 pages
