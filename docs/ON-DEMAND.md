# ปรับปรุงการเปิดฟังและรูปคลื่น — 11 พฤศจิกายน 2026

ระบบเตรียมรูปคลื่น 160 bins และพรีวิว 12 วินาทีผ่านคิวถาวรบน backend หลังพบเสียง ไม่ต้องรอผู้ใช้กดฟัง รูปคลื่นของเสียงยาวอ้างอิงช่วงพรีวิว 12 วินาที ไม่ใช่ทั้งไฟล์ โดยรับข้อมูลบางช่วงผ่าน HTTP Range ไม่เก็บต้นฉบับเต็ม พรีวิว server จำกัด 256 MiB; รูปคลื่นยังคงอยู่ใน metadata แม้พรีวิวถูก evict

ใช้ worker เบื้องหลังหนึ่งตัว และมี decoding/network slot รวมสองช่อง จึงเหลือช่องให้คำขอฟัง เสียงเดียวกันใช้ single-flight lock และ reuse cache; cache hit ไม่เปิด Drive อีก แอปอุ่นพรีวิวขนาดเล็กของเสียงแรกในรายการและเสียงที่ชี้เมาส์ ไม่รับต้นฉบับ การเล่นตรวจ request ล่าสุดก่อนโหลดเข้า audio device และไม่แสดง loading ทั้งตารางเมื่อ metadata อัปเดตเบื้องหลัง

ZIP ใช้สอง entry streams ขนานกันและรอทั้งคู่ก่อน retry แคช Range สูงสุด 4 × 8 MiB ใน RAM ใช้ key file ID + content version เพื่อไม่อ่านข้อมูล 8 MiB เดิมซ้ำทุกไฟล์ย่อย และตรวจ ownership ของ output folder ครั้งแรกต่อ job run ก่อน reuse ยังคง CRC/SHA, resumable upload, path/size limits และการ pause

ZIP index อ่าน header ครั้งละ 64 KiB พร้อม deadline แยก 120 วินาที บันทึก start/compressed size/method ที่ผ่าน validation เพื่อให้พรีวิวที่ตามมาอ่านเฉพาะ entry นั้น ไม่ต้องวนตรวจ directory ทุกครั้ง ปุ่มสแกนใหม่ retry คิว ZIP ของ root นั้นด้วย

BPM ใช้ filename declaration ก่อน (รองรับ BPM prefix/suffix/ตัวคั่น) ปฏิเสธ take/pack/frequency numbers และเลขกำกวม ปรับ onset resolution เป็น 400 Hz พร้อมตรวจช่วงห่างที่สม่ำเสมอเพื่อลด half-time error และ interpolation ของ autocorrelation คีย์ใช้ spectral peaks ที่ปรับตำแหน่งยอด + normalized profile correlation และ confidence margin; เสียงกลอง/FX ไม่เดาคีย์จากสเปกตรัมถ้าไม่มี declaration Owner overrides อยู่เหนือค่าที่วิเคราะห์เสมอ ไม่ใช่อัลกอริทึม server ของ Splice และยังไม่ได้เทียบความแม่นยำกับ corpus ที่มี ground truth

หน้า catalog มี Instrument/Genre/Key center/major/minor/BPM range/exact/Loop/One-shot/Downloaded/tag แบบผสมได้ ล้างแยก chip ได้ และกดชื่อแพ็กในแต่ละเสียงเพื่อดูสมาชิก Pack ID/ตำแหน่งไฟล์เดิมไม่เปลี่ยนเมื่อซ่อนชื่อ root จากการแสดงผล

---

# รับเสียงเฉพาะเมื่อใช้

นโยบายนี้ใช้กับ backend ที่รันบน Mac หรือ cloud เหมือนกัน การสแกน root ไม่ดาวน์โหลดต้นฉบับทุกเสียง การฟังพรีวิวไม่เขียนต้นฉบับเต็มลงดิสก์ ส่วนต้นฉบับถาวรในแอปเกิดจากการลาก Prepare หรือ Export เท่านั้น

## เส้นทางข้อมูล

1. **Metadata:** Drive folders/Changes → Auto Pack → published metadata พร้อม `analysisState: pending` → catalog delta/SSE → SQLite ของแอป ไม่สร้าง background original jobs
2. **Preview:** Signed preview URL → พรีวิวที่ cache แล้ว หรือ HTTP Range จาก Drive → decoder ใน blocking worker → clip ไม่เกิน 12 วินาที → mono 16 kHz WAV ขนาดเล็ก ผล waveform/BPM/key ส่งผ่าน delta ไม่ pin ต้นฉบับ
3. **Original:** คำขอจากบัญชี active → ตรวจ source/version → รับเฉพาะเสียงที่เลือกใน staging → ตรวจ decoder/ขนาด/hash → manifest อายุสั้น → native รับและตรวจ SHA-256 → pin ในคลัง DAW ถาวร
4. **ZIP:** อ่านสารบัญและตรวจ path/symlink/ขนาดก่อนใช้ อ่านและคลายเฉพาะ member ที่เลือก การฟังคลายแบบ stream ในหน่วยความจำ การใช้จริงเก็บเฉพาะ member ที่เลือกใน staging ไม่แตกทั้ง archive ลงดิสก์

Range adapter เก็บ encoded page ครั้งละ 1 MB ใน RAM จำกัดข้อมูลที่อ่านเพื่อพรีวิว 64 MB และเวลา 30 วินาที รวม decoded audio ไม่เกินขีดจำกัด 96 MB เดิม ถ้า Drive ไม่ยอมส่ง Range สำหรับไฟล์ใหญ่ จะปฏิเสธพรีวิว ไม่เปลี่ยนไปดาวน์โหลดทั้งไฟล์ลงดิสก์ ไฟล์เล็กอาจถูกอ่านครบใน RAM เพื่อสร้างพรีวิว แต่ไม่ถูกเก็บเป็นต้นฉบับ

## พื้นที่และความปลอดภัย

- แอป: preview cache เริ่ม 4 GB, คลังถาวรเฉพาะเสียงที่ใช้ และพื้นที่รับไฟล์ที่ผู้ใช้ร้องขอ
- Backend: preview cache 256 MB แบบ LRU; staging 2 GB และล้างเมื่อไม่ใช้งานเกิน 15 นาที
- ตรวจพื้นที่สำรองเริ่มต้น 10 GB ก่อนรับ media ใหม่ สามารถเปิด metadata/อ่าน cache เดิมได้แม้พื้นที่ต่ำกว่าขีดนี้
- มี reference-counted lease ป้องกันการล้างไฟล์ขณะส่ง response ตรวจขอบเขต cache และปฏิเสธ symlink ของ staging
- Google token อยู่ backend เสมอ ลูกค้าได้รับเฉพาะ metadata และลิงก์ media ที่ตรวจสิทธิ์/ลงลายเซ็นแล้ว
- ชื่อหรือ tags ไม่เปลี่ยน path ของไฟล์ที่ pin ในแอปแล้ว การนำ root ออกหรือเปลี่ยน content version ไม่ลบไฟล์ DAW ที่ใช้แล้ว

## อัปเกรดข้อมูลเดิม

เพิ่ม `analysis_state` ในฐานข้อมูล server แบบเข้ากันได้ย้อนหลัง และ `analysisState` ในข้อมูลเสียง รุ่นเก่าที่มี waveform อ่านต่อได้

ยกเลิก audio jobs เดิมที่ queued/retry/running และสแกน metadata ใหม่แทน Migration ตรวจเฉพาะ prepared files ที่บันทึกเป็น cloud ภายใต้พื้นที่ assets ส่วนตัวของ backend พร้อม partial ที่ชื่อเป็น hash ใน incoming เดิม ไม่แตะฐานข้อมูลหรือคลังถาวรของแอปลูกค้า และไม่ลบไฟล์ที่ชี้ออกนอกพื้นที่ assets ที่ backend เป็นเจ้าของ

## ข้อจำกัดที่ต้องเห็นใน UI

การเพิ่มคลังไม่ทำให้ทุก waveform พร้อมทันที แสดงสถานะรอจน worker เบื้องหลังเตรียมพรีวิว/รูปคลื่นเสร็จ ความยาวที่ container ไม่รายงานแสดงเป็นขีด ข้อมูลวิเคราะห์จากพรีวิวเป็นข้อมูลประมาณจากช่วงเสียงนั้น ไม่ใช่การวิเคราะห์ทั้งต้นฉบับ

พรีวิวครั้งแรกขึ้นกับ Drive และการถอดเสียง พรีวิวที่ cache แล้วใช้ซ้ำได้โดยไม่อ่านต้นฉบับซ้ำ การลากเสียงที่ยังไม่มีไฟล์ต้องรอการรับต้นฉบับ ถ้าปล่อยเมาส์ก่อนเสร็จจะไม่สร้าง gesture ใหม่เอง

เชื่อม Supabase/Google Drive จริงแล้ว ส่วนการลากเข้า FL Studio/Ableton ยังต้องรับงานจาก runtime จริง ผล HTTP fixture ไม่เท่ากับผ่าน DAW ดู [VALIDATION.md](VALIDATION.md) และ [SPLICE-RUNTIME.md](SPLICE-RUNTIME.md)
