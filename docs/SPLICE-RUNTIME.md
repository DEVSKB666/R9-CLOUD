# ผลตรวจ runtime ของ Splice 5.4.14

ตรวจวันที่ 10 พฤศจิกายน 2026 ด้วย skill `reverse-engineer-anything` เป้าหมายคือแยกการฟังพรีวิว การรับต้นฉบับ และ native drag โดยไม่ซื้อหรือ license เสียงเพิ่ม

## สิ่งที่ตรวจได้จริง

เปิด executable `/Applications/Splice.app/Contents/MacOS/Splice` ด้วย subprocess ที่เป็นเจ้าของและมีอายุสูงสุด 90 วินาที เปิด CDP/Inspector เฉพาะ loopback ชั่วคราว ใช้ REA อ่านข้อมูลแบบ passive ไม่ประเมิน JavaScript ไม่เรียก IPC และไม่กรอกหรือเปลี่ยน credentials ไม่แก้ app package หรือ fuses

- Runtime รายงาน Splice 5.4.14, Electron 38.4.0 และ Chrome 140.0.7339.240
- พบ page `Splice Desktop` ที่ `desktop-main/index.html` ของแอปที่ติดตั้งจริง
- Runtime โหลด `desktop-main/main.daaaf99069994f06.js` โดย CDP hash เป็น `c6a5123d1a8de836b6aa7a2f8c21533ce5cebd5369b6192ddbcd6328c214d965` ตรงกับ SHA-256 ของไฟล์ shipped artifact ที่ตรวจแบบ static ไว้ก่อนหน้า นี่เป็นหลักฐานเชื่อม runtime bundle กับไฟล์ที่ศึกษา ไม่ใช่หลักฐานว่าฟังก์ชันพรีวิว/ลากทุกเส้นทางถูกเรียก
- ตรวจ renderer สองช่วงแล้วพบ DOM 58 nodes และ `APP-SIGNIN-PROGRESS` ทั้งสองครั้ง ยังไม่ถึงรายการเสียงหรือปุ่มพรีวิว/ลาก

หลักฐาน REA:

| การตรวจ | Evidence ID |
| --- | --- |
| ค้นหา Electron target | `ev_3c5dcd5f1802436b4f3c5ffcfa206f6c98f685bcc6a6fc1ccfa2de229bd88c59` |
| Passive page 5 วินาที พร้อม runtime script hash | `ev_76bebcfbc807f3c5d4456ce8c672c0d634c7919eea6a46a3680f04c1951acf3f` |
| ค้นหา main Inspector target | `ev_60c893da6c4a306638e8ad71b8cdc95ed4e6fe89240caa308d00375964887f99` |
| Passive page รอบที่สอง | `ev_ba4ad98c4ee48fdbb412b6a432b22f490f26a0c8001e211813b71c04cc7b841a` |

เก็บ complete records ของการตรวจเหล่านี้ พร้อมข้อมูล launch/cleanup ใน `~/.codex/research/splice-5.4.14/runtime-passive-2026-11-10.json` ไม่เก็บ stdout/stderr ของแอปเพื่อหลีกเลี่ยงข้อมูลบัญชีใน log

## ข้อจำกัดที่พบ

1. REA active Electron capture ก่อนหน้านี้ติด `hook_conflict` หลักฐาน `ev_42da12c39af1dff97a45b3af492cc684634e9ffb9f7d39ca4ebd61b7a08baf81` จึงไม่ได้ใช้เป็นผลยืนยันพรีวิวหรือ drag และไม่เรียกซ้ำด้วย input เดิม
2. เส้นทาง REA process capture พบว่า optional binary `@lydell/node-pty-darwin-arm64/pty.node` ขาด การเรียกนั้นไม่เริ่ม target เลย จึงเปลี่ยนเป็น ordinary-pipe launcher แทน ไม่มีการติดตั้งหรือแก้ provider
3. Main Inspector endpoint ตอบข้อมูลได้ แต่ REA ไม่พบ target ที่รับเข้าได้ โดยรายงาน `unsupported_location: 1` จึงไม่ได้แนบ main-process Inspector
4. Passive Electron capture จำกัดขอบเขตที่ local file target: มี remote resources/scripts ถูกกรองออก จึงใช้การไม่พบ request ในผลนี้พิสูจน์ว่าไม่มีการดาวน์โหลดไม่ได้
5. ไม่ได้กระตุ้นการฟังหรือ native drag เพราะ renderer ยังอยู่หน้า sign-in progress ไม่มีการ bypass authentication หรือเปลี่ยน account state เพื่อให้ผ่าน

## ข้อสรุปและสิ่งที่ยังไม่ยืนยัน

ยืนยันได้ว่า Splice ที่ติดตั้งรันจริง และ renderer โหลด bundle เดียวกับที่ศึกษาแบบ static แต่ยังไม่ยืนยันจาก runtime ว่าการฟังเสียงหนึ่งเสียงเขียนไฟล์ชนิดใดหรือมีขนาดเท่าใด รวมถึงยังไม่ยืนยันพฤติกรรม drag เมื่อไม่มีต้นฉบับในเครื่อง

หลักฐาน static ยังคงแยกเส้นทาง `preview_url`/AudioBuffer และ temporary MP3 ออกจากต้นฉบับ สำหรับ native drag พบการตรวจ `downloaded`/`localInfo.path` แล้วส่งให้ Electron `startDrag` ดู [RESEARCH.md](RESEARCH.md) เอกสาร Splice ระบุว่าเสียงต้อง licensed และ synced ลงเครื่องก่อนลากได้ [Splice: drag multiple samples](https://support.splice.com/en/articles/9397330-how-do-i-drag-multiple-samples-at-once-into-my-daw)

การรับงาน runtime ที่เหลือคือบันทึกเครือข่ายและขนาดไฟล์ก่อน/หลังการฟัง เสียงที่ยังไม่ sync และเสียงที่ sync แล้ว ระหว่างผู้ใช้ทำ gesture ในหน้าคลังที่เข้าได้จริง ใช้เสียงที่มีสิทธิ์อยู่แล้ว ไม่ต้องซื้อเพิ่ม ผลที่ยังไม่สังเกตต้องคงเป็น pending

## Cleanup

Owned root PID 77280 สิ้นสุดด้วย exit code 0 ภายใต้ launcher ที่จำกัดเวลา 90 วินาที ตรวจยืนยันว่า CDP/Inspector ports 19521 และ 19522 ปิด และไม่มี process ใต้ `/Applications/Splice.app/` เหลืออยู่ ผล launcher ไม่แยกว่าจบเองหรือรับคำสั่ง terminate เมื่อครบเวลา ไม่มีการ kill process ที่ไม่ทราบเจ้าของ ไม่มีการติดตั้ง package หรือเปลี่ยน credentials
