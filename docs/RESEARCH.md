# หลักฐานและการนำมาใช้

ศึกษา shipped artifacts ของ Splice 5.4.14 ในเครื่องด้วย skill reverse-engineer-anything/REA ก่อนลงรายละเอียด implementation ไม่คัดลอกเครื่องหมายการค้า ภาพ pack หรือ sample ของ Splice

- `/Applications/Splice.app/Contents/Resources/app/index.js` ส่วน native drag (ประมาณบรรทัด 169437+) ส่ง file paths ให้ Electron `event.sender.startDrag`
- renderer `desktop-main/main.daaaf99069994f06.js` ตรวจ licensed, downloaded และ localInfo.path ก่อนส่ง path จริง Preview ใช้ previewUrl แยก เมื่อไฟล์ยังไม่พร้อมมี toast ให้ดาวน์โหลด/เพิ่ม library
- ผลวิเคราะห์เป็น static evidence บางส่วนถูกจำกัดความยาว ไม่ใช่การยืนยัน runtime ทุกกรณี เก็บหลักฐาน local ที่ `~/.codex/research/splice-5.4.14/desktop-evidence.json` และ `desktop-summary.json`; root artifact SHA-256 `9148fc5a7f0033b861e144f718884c60d50d24637935a7cebb8f63d09b783bc5`
- REA MCP renderer evidence ID `ev_7dc61b37ad11c0463b5d601e5ed218d5328e731a84172f2deae9e16e2a445c7e`, summary `ev_a52fd114fdfdf00efcab7bb3e2fba8d4805646ad2bbaf1e45666f35401110c8e`

[Splice: ลากหลาย samples ต้อง sync ก่อน](https://support.splice.com/en/articles/9397330-how-do-i-drag-multiple-samples-at-once-into-my-daw) สอดคล้องกับหลักฐานว่า DAW ได้รับไฟล์ที่อยู่ในเครื่อง จึงใช้ automatic selected-file delivery แทนการอ้างว่า cloud URL ลากเข้า DAW ได้โดยไม่มีเวลาโหลด

[Ableton: Collect All and Save](https://help.ableton.com/hc/en-us/articles/209775645-Collect-All-and-Save) อธิบายการรวมเสียงเข้าโปรเจกต์ เราเก็บ path ถาวรเพื่อให้ไฟล์เดิมอยู่ต่อ แต่ผู้ใช้ยังต้อง collect เมื่อย้ายโปรเจกต์

## Splicerr

ตรวจ source ของ [Robert-K/splicerr](https://github.com/Robert-K/splicerr): `src/lib/shared/drag.svelte.ts` รอ `saveSample(singleAsset)` ก่อน startDrag ส่วน `files.svelte.ts` รับไฟล์ที่เลือกและ reuse ไฟล์เดิม แนวคิดนี้เหมาะกับแอปนี้ แต่บางเส้นทางของโครงการแปลง MP3 preview เป็น WAV จึงไม่ได้ทำให้ได้ต้นฉบับ lossless เราใช้ต้นฉบับจาก Owner พร้อม checksum

`package.json` ของ Splicerr ระบุ MIT แม้ GitHub license detection จะเป็น null/ไม่มี LICENSE แยก ไม่ได้นำ source มาใส่โครงการนี้ Splicerr ไม่ใช่แหล่งแพ็กฟรีที่ให้สิทธิ์แจกไฟล์ Splice ต่อ

แหล่งที่พิจารณาให้ Owner นำเข้าตามสิทธิ์ได้ในอนาคต: [VCSL CC0](https://github.com/sgossner/VCSL), [Stargate public-domain pack](https://github.com/stargatedaw/stargate-sample-pack) รุ่นนี้ยังไม่ดึงแพ็กเหล่านี้อัตโนมัติ

## UI

ใช้ skill ui-ux-pro-max และ component จาก [GlassyUI](https://glassyui.com/): GlassButton, GlassSwitch และ provider เก็บ MIT attribution ใน `src/components/glassyui/LICENSE` รอบ redesign ปรับเป็น library-first แบบ macOS โทนกลางและชมพูแดง ใช้ native Liquid Glass บน macOS 26+ พร้อม vibrancy fallback และ CSS blur เฉพาะพื้นผิวจำเป็น มี dark/light/system และ reduced motion/transparency งานภาพแพ็กเป็น CSS artwork ของโครงการ ไม่มีรูปแพ็กจาก Splice ดูรายละเอียดใน [UI-REDESIGN.md](UI-REDESIGN.md)


## ตรวจ runtime เพิ่มเติม

[ผล runtime ของ Splice](SPLICE-RUNTIME.md) ยืนยันว่า renderer รัน bundle/hash เดียวกับ static artifact แต่หยุดที่ APP-SIGNIN-PROGRESS จึงยังไม่สังเกต gesture พรีวิว/ลากจริง การแก้ [on-demand media](ON-DEMAND.md) ของเราอ้างพฤติกรรมที่พิสูจน์ได้และทดสอบแยกกับ HTTP fixture ไม่อ้างว่าเห็น Splice ดาวน์โหลดต้นฉบับระหว่างลากครั้งแรกแล้ว

## รูปคลื่นและพรีวิว — 11 พฤศจิกายน 2026

ใช้ REA วิเคราะห์ renderer เดิมแบบ static ซ้ำเฉพาะไฟล์ `desktop-main/main.daaaf99069994f06.js` หลักฐาน parent `ev_55909850d411fffb1b6ef00a017a0f8ce2463c8fe3a5080c0f91d5953129cad5` และ summary `ev_1bc3865ef3a864b816d4bc4488b87a9e97c6a8045bd32bf17dbe1d1d502a3e28` การวิเคราะห์ semantic ถูกจำกัด result budget จึงไม่ถือว่าได้ call graph ครบ

ตรวจข้อความใน shipped bundle/hash เดิมโดยตรง พบ `files.find(asset_file_type_slug === Waveform)` แล้ว `waveformService.getWaveform(url)` ซึ่งเรียก HTTP สำหรับข้อมูล waveform แยกจาก `fetch(preview_url).arrayBuffer()` / `decodeAudioData` ของ preview และ GraphQL ขอ bpm/key เป็น metadata ไม่พบหลักฐานที่อธิบายอัลกอริทึมตรวจ BPM/key ฝั่ง server ของ Splice จึงไม่อ้างว่าของเราใช้อัลกอริทึมเดียวกัน ไม่มีการเรียก private API/ดาวน์โหลด sample ของ Splice ในรอบนี้

Summary และ source observations พร้อม offset แบบ Unicode codepoint อยู่ใน `artifacts/splice-catalog-*.json` (ไฟล์ generated ไม่รวม Git) รูปแบบ filters อ้างอิง [Splice Finding sounds](https://support.splice.com/en/articles/8652594-finding-sounds) ส่วนแนวทางประเมินความมั่นใจอ้างหลักการใน [Essentia RhythmExtractor2013](https://essentia.upf.edu/reference/std_RhythmExtractor2013.html) ไม่ได้นำ implementation หรือ dependency ของ Essentia มาใช้

## การแสดง waveform ของ Splice และ FL Studio — 23 พฤศจิกายน 2026

- **Splice 5.4.14** รายการเสียงใน renderer มีการเก็บ Promise ต่อรายการสำหรับข้อมูลคลื่นที่ได้จาก URL แยก ใน `623.1ff342ae15af7b5f.js` จุด 3894 และ `main.daaaf99069994f06.js` จุด 2635052. ใน bundle หลัก ตัวรับข้อมูลปรับสเกลแอมพลิจูดแบบลอการิทึมที่จุด 2884703 ส่วนตัววาด Canvas 2D ในโมดูล `99477` ใช้ขนาดพื้นที่และ device pixel ratio แล้ววาดแท่งจากข้อมูลที่ปรับความละเอียดแล้ว จุดอ้างอิงคือ 1601370–1603317. ออฟเซตทั้งหมดนับเป็นอักขระจากต้นไฟล์. REA วิเคราะห์ chunk รายการเสียงใน `ev_ac91291b96c6fbdd1c8cdbe69ebd06a514cf00318304d422224197d2bb57476d` และ bundle หลักใช้ผล REA จากรอบก่อนร่วมกับการอ่านจุดเฉพาะบน SHA-256 `c6a5123d1a8de836b6aa7a2f8c21533ce5cebd5369b6192ddbcd6328c214d965`.
- **FL Studio 26.1.3.5336** REA ระบุ arm64 slice ของ `FLEngine_x64.dylib` ใน `ev_ee3d5f402cb678d294a0a63c5ef4d2f32677842ffd2e08185e51aa0ee12f6666`. พบ `TWaveformCacheComputeJobImpl` ที่ออฟเซต `0x3422551` จากต้นไฟล์ และ `TWaveformCacheProcessor` ใน slice เดียวกัน. ชื่อเหล่านี้เป็นหลักฐานว่ามีส่วนคำนวณและแคชคลื่นในเอนจิน. คู่มือยืนยันว่า Sampler แสดงคลื่นของเสียงที่โหลดไว้พร้อมการซูม และ Fast sample preview ใช้การสตรีมเสียงจาก Browser. [Sampler Channel](https://www.image-line.com/fl-studio-learning-content/fl-studio-online-manual/html/chansettings_sampler.htm) · [Fast sample preview](https://www.image-line.com/fl-studio-learning-content/fl-studio-online-manual/html/envsettings_general.htm)
- หลักฐานสองชุดมาจากไฟล์ที่ติดตั้งและคู่มือ การวัดเวลา cold/warm ของสองโปรแกรม และวิธีสร้าง peaks ภายในเซิร์ฟเวอร์ Splice หรือรายละเอียดอัลกอริทึมแคชของ FL Studio ยังไม่ยืนยัน.
- **Edison** ใน FL Studio รุ่นเดียวกัน ตรวจ arm64 slice ของ `Edison_x64.dylib` ด้วย REA หลักฐาน `ev_09d0ce05e8ddf5b1884226558e07e9ad7739d1c7e1f34f3b993fc4f0329ca6f4` และตรวจข้อความในไบนารีที่ออฟเซต `0x8197bc` (Fancy mode) กับ `0x812da1` (Display waveform / spectrum) จากต้นไฟล์ คู่มือยืนยันตัวเลือก Fancy, waveform แยกจาก spectrum และการดูสัญญาณหลายช่อง เครื่องมือ decompile ยังไม่มี provider ที่พร้อมใช้งาน จึงยืนยันสูตรวาดภายในไม่ได้ [คู่มือ Edison](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/plugins/Edison_3.htm)
- **SampleVault Dev** วาดซองคลื่นต่อเนื่องจาก signed min/max เดิมของคลัง แต่ละช่วงบนแกนนอนอ้างช่วงเวลาของ peaks จริง กราฟขนาดใหญ่แสดงสองช่องสเตอริโอและเส้นแบ่งเวลา ตำแหน่งที่ลากกรอแยกจากตำแหน่งที่เล่นอยู่ และใช้ SVG clip บนรูปทรงเดิมเมื่อเล่นต่อ

## Piano roll ของ FL Studio

- ตรวจ arm64 slice ของ `FLEngine_x64.dylib` ด้วย REA หลักฐาน `ev_cfb48fb21afecf3aa384c3d1a19d0ac76ae6cd548d4793998c890cbf96d5a647` พบข้อความ `TPianoRoll` ที่ `0x32438c9`, `TimeSignature` ที่ `0x323c8fa` และ `Snap to grid` ที่ `0x39af13f` ออฟเซตอ้างจากต้นไฟล์ ข้อความยืนยันชื่อที่ติดมากับไบนารี ส่วนพฤติกรรมอ้างอิงคู่มือผู้ผลิต [คู่มือ Piano roll](https://www.image-line.com/fl-studio-learning-content/fl-studio-online-manual/html/pianoroll.htm)
- คู่มือระบุว่าเวลาเริ่มและความยาวโน้ตอ้างอิง PPQ และ MIDI note 60 ใช้ชื่อ C5 ใน FL Studio การแสดงผล SampleVault ใช้ข้อมูลเหล่านี้สร้างกริดของตัวเอง พร้อมอ่าน tempo และ time-signature events จากไฟล์ Standard MIDI [Piano roll Scripting API](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/pianoroll_scripting_api.htm)
