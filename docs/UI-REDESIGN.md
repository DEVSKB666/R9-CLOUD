# SampleVault macOS Glass UI

## ทิศทางและโครงสร้าง

Library เป็นจุดเริ่มต้น มีแพ็กด้านบนและตารางเสียงด้านล่าง โทน charcoal/ขาวอมชมพู ใช้ rose accent สำหรับ selection และคำสั่งหลัก ส่วน player เป็นแคปซูลลอย ฟอนต์ระบบ macOS พร้อม Thonburi สำหรับไทย ขอบโค้งและแสงกระจกใช้ตามลำดับชั้นของพื้นผิว

- `src/styles/app.css`: theme tokens และ responsive rules ชุดเดียว
- `src/app/`: `App.tsx` (เลือกหน้า + sidebar) และ `shell/` คือ Player, Inspector, CommandPalette, SoundActions ที่อยู่ทุกหน้า
- `src/pages/<หน้า>/`: โค้ดของแต่ละหน้า แยกโฟลเดอร์ตามเมนู (ดูแผนผังด้านล่าง)
- `src/components/ui/`: Primitives (Sheet, Popover, IconButton), Waveform, PageSections ที่ใช้ร่วมหลายหน้า
- `src/hooks/useWorkspace.ts`: query/selection/session/catalog และ track metadata cache ที่จำกัด 300 รายการ
- `src/hooks/playback.ts`: external playback store ตรวจสถานะครั้งละหนึ่งคำขอ แถวที่ไม่เล่นไม่อัปเดตตาม playhead
- `src/hooks/useDelivery.ts`: gesture identity/cancel และการเตรียมต้นฉบับ
- `src/hooks/useWindowLayout.ts`: ขนาด Companion และคืนขนาดหน้าต่างเดิมให้พอดีหน้าจอ
- `src-tauri/src/appearance.rs`: native appearance ที่ใช้ร่วมกันเมื่อเปิดแอป เปลี่ยน settings เปลี่ยน system theme และเปิดจาก Dock อีกครั้ง

## โครงสร้างโฟลเดอร์ `src/`

```
src/
  main.tsx               จุดเริ่มแอป
  app/                   App.tsx + shell/ (Player, Inspector, CommandPalette, SoundActions, UpdateBanner)
  launch/                Intro, หน้าโหลด, Onboarding
  pages/
    library/             เสียงทั้งหมด + รายการโปรด (LibraryView, CatalogFilters, SavedFilters)
    packs/               แพ็กเสียง (PackGallery, PackCard)
    artists/             ศิลปิน
    media/               พรีเซ็ต + MIDI (MediaCatalog, MidiRoll)
    stems/               แยก Stems
    settings/            ตั้งค่า
    admin/               ผู้ดูแลระบบ (OwnerPage และเครื่องมือ catalog/drive/pack)
    auth/                เข้าสู่ระบบ
  components/            ใช้ร่วมหลายหน้า: ui/, art/, glassyui/ (MIT), reactbits/
  hooks/                 state ที่ใช้ร่วม (workspace, playback, delivery, waveforms)
  lib/                   api, i18n, types, remoteCache, search/
  motion/ preview/ styles/ locales/ assets/ test/
```

ไฟล์ที่ใช้เฉพาะหน้าเดียวอยู่ใต้ `pages/<หน้า>/` ส่วนไฟล์ที่ใช้ตั้งแต่สองหน้าขึ้นไปอยู่ใน `components/`, `hooks/` หรือ `lib/` และ test อยู่ข้างไฟล์ที่มันทดสอบ

## ขนาดหน้าต่าง

| ความกว้างแบบ logical pixels | Layout |
| --- | --- |
| 1440 ขึ้นไป | Sidebar เต็ม และ inspector 300px เมื่อเปิด |
| 1024–1439 | Sidebar 208px และ inspector เป็น sheet |
| 760–1023 | Sidebar rail 64px และ inspector เป็น sheet |
| 420–759 | Companion, navigation drawer และแถวเสียงแบบย่อ |

หน้าต่างหลักเริ่ม 1280×800 ขั้นต่ำ 760×560 Companion ใช้ 460×600 ขั้นต่ำ 420×480 ลด minimum ก่อนปรับขนาดและคืน minimum หลังออก เพื่อให้ macOS ยอมเปลี่ยนขนาด การสลับคง query, selection และ playback ใน App เดิม

## Material และ accessibility

ใช้ `LiquidGlassRegular` และ `UnderWindowBackground` ตามความสามารถของ macOS ตั้ง `interactive: false` เพื่อรักษาความนิ่งของพื้นหลัง ปิด native effects และใช้พื้นทึบเมื่อเลือก Reduce transparency ถ้าตั้ง material ไม่สำเร็จใช้พื้นทึบพร้อมบันทึกข้อผิดพลาด อ้างอิง [Tauri windowEffects](https://v2.tauri.app/reference/config/#windoweffectsconfig)

Frontend เคารพ system theme, reduced motion และ reduced transparency รวมกับค่าที่ผู้ใช้เลือก มีขนาดตัวอักษร 90–120% และ density สองแบบ แถวเสียงใช้ [TanStack Virtual](https://tanstack.com/virtual/latest/docs/introduction) พร้อมวัดความสูงจริง ใช้ Radix สำหรับ focus trap, Escape และคืน focus รวมถึงกรณีเปิด inspector จาก menu item ที่ถูก unmount

⌘K ค้นหา, Space เล่น/หยุดเมื่อไม่ได้อยู่บน input/control/dialog, ลูกศรเปลี่ยนแถว กด Enter ที่ drag handle เพื่อเตรียมไฟล์แทนการลาก เมนูมี Prepare original, Export และ Show in Finder ไฟล์ที่จะส่งเข้า DAW ยังผ่านขั้นตอนตรวจและเก็บในคลังถาวรเดิม

## ตรวจภาพที่ยังต้องทำ

Automated tests ยืนยัน logic บางส่วนและ DOM virtualization เท่านั้น ไม่สามารถยืนยันคุณภาพภาพจริงจาก JSDOM ได้ CUA/browser host ของ session ยังเชื่อมต่อไม่ได้ จึงคงรายการนี้เป็น pending:

1. 460×600, 760×560, 1024×768, 1280×800 และ 1600×1000; ตรวจว่า player/focus/scroll ไม่บังข้อมูล
2. ภาษาไทย/อังกฤษ × dark/light/system × ตัวอักษร 100/120% × comfortable/compact
3. เปิด filters, notifications, context menu, inspector, Sign-in และ role-based Owner access; ตรวจตำแหน่ง overlay/focus/Escape
4. สลับ Companion ขณะค้นหาและเล่นเสียง; ตรวจขนาดคืนเดิมกับจอที่เล็กลง
5. เปิด native app บน desktop wallpaper หลายสี; ตรวจ glass/vibrancy และ Reduce transparency/motion
6. ลอง preview และ native drag ใน FL Studio/Ableton รวมถึง save/reopen หลังล้าง preview cache

## Preview สำหรับพัฒนา

รัน `npm run dev` แล้วเปิด `http://127.0.0.1:1420/?preview=1` ข้อมูลจำลอง 192 เสียง/8 แพ็ก ตั้งสถานะด้วย `state=empty|loading|error` และ `account=guest|customer` ได้ fixture ไม่มี cloud credentials หรือ native file access ปฏิเสธคำสั่งจัดการบัญชีและไฟล์จริง ส่วน settings/favorites/mock playback เป็นข้อมูลชั่วคราวในหน่วยความจำ

Native Tauri และ production ไม่เปิดโหมดนี้ เงื่อนไข import ใช้ `import.meta.env.DEV && !isTauri()` ไม่มีการเปลี่ยน production authentication หรือ Tauri file capabilities เพื่อให้ preview ทำงาน

การแพ็กแอปพักไว้ตามคำสั่งผู้ใช้ ตัวติดตั้งเดิมไม่รวม redesign นี้

รอบ 11 พฤศจิกายน 2026 เพิ่ม Presets, Owner catalog/category editor, artwork picker และ Drive/ZIP queue ตรวจ screenshot แบบ headless ที่ 460/760/1024/1440 px แล้ว รายละเอียดและข้อจำกัดของการตรวจภาพอยู่ใน [VALIDATION](VALIDATION.md) ภาพนี้ไม่ยืนยัน native material หรือ DAW drag/drop
