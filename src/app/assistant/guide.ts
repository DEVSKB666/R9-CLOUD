/**
 * How R9 CLOUD works, for the assistant's `app_help` skill. Each topic says
 * only what the app's own pages do, with the names they show, so an answer
 * about the app is the app's own word. A question outside these topics gets
 * "the guide does not cover that", never a guess.
 */
import type { Page } from "../../lib/types";

export interface GuideTopic {
  id: string;
  title: { th: string; en: string };
  page?: Page;
  steps: { th: string[]; en: string[] };
}

export const GUIDE: GuideTopic[] = [
  {
    id: "library",
    title: { th: "คลังเสียง", en: "The sound library" },
    page: "library",
    steps: {
      th: ["เปิด \"เสียงทั้งหมด\" ในแถบซ้าย", "กดปุ่มเล่นหรือกด Space เพื่อฟัง ลูกศรขึ้นลงเลือกเสียงถัดไป", "ลากที่จับ ⋮⋮ ไปวางใน DAW ได้เลย เสียงจะเตรียมไฟล์ต้นฉบับให้เอง", "เมนู … ของเสียงมี เพิ่มรายการโปรด, เตรียมไฟล์ต้นฉบับ และส่งออกเสียง"],
      en: ["Open All sounds in the sidebar.", "Press play or Space to listen; the arrow keys move to the next sound.", "Drag the ⋮⋮ handle into your DAW: the original is prepared for you.", "A sound's … menu has Favorite, Prepare original and Export sound."],
    },
  },
  {
    id: "views",
    title: { th: "มุมมองคลังเสียง", en: "Library views" },
    page: "library",
    steps: {
      th: ["ใช้ปุ่มสลับมุมมองบนแถบเครื่องมือ: รายการ, กะทัดรัด, แกลเลอรี หรือโฟลเดอร์", "มุมมองโฟลเดอร์แสดงหมวดและแพ็กทางซ้ายแบบ FL Studio", "แอปจำมุมมองที่เลือกไว้ และตั้งได้ใน ตั้งค่า > การแสดงผล"],
      en: ["Use the view switch on the toolbar: List, Compact, Gallery or Folders.", "Folders shows categories and packs on the left, like FL Studio's browser.", "The app remembers your view; it is also in Settings, Appearance."],
    },
  },
  {
    id: "search",
    title: { th: "ค้นหาเสียง", en: "Searching" },
    page: "library",
    steps: {
      th: ["พิมพ์ในช่องค้นหาด้านบน หรือกด / เพื่อไปที่ช่อง", "พิมพ์เป็นประโยคแล้วกด Enter ให้ AI แปลงเป็นตัวกรอง เช่น \"kick หนักๆ 140\"", "ตัวกรองเครื่องดนตรี แนวเพลง คีย์ BPM และวันช็อตหรือลูป อยู่ใต้ช่องค้นหา"],
      en: ["Type in the search box at the top, or press / to jump to it.", "Type a sentence and press Enter to let the AI turn it into filters, such as \"punchy kick 140\".", "Instrument, genre, key, BPM and one-shot/loop filters sit under the search box."],
    },
  },
  {
    id: "match",
    title: { th: "จับคู่กับโปรเจกต์ FL Studio", en: "Matching your FL Studio project" },
    page: "library",
    steps: {
      th: ["เปิด FL Studio ไว้ แอปจะอ่าน BPM ของโปรเจกต์แบบสดผ่าน R9 Chords Link", "กดปุ่ม \"จับคู่กับโปรเจกต์\" บนคลังเสียง จะเห็น BPM และคีย์ของโปรเจกต์", "เลือกความใกล้ ±2, ±5 หรือ ±10 BPM แล้วกด \"แสดงเสียงที่เข้ากัน\"", "ถ้าไม่ได้เปิด FL ให้กด \"เลือกไฟล์ .flp\" หรือพิมพ์ BPM เอง"],
      en: ["Keep FL Studio open: the app reads the project tempo live through R9 Chords Link.", "Press Match my project on the library to see the project's BPM and key.", "Pick how close (±2, ±5 or ±10 BPM) and press Show sounds that fit.", "Without FL open, press Choose a .flp file or type the BPM."],
    },
  },
  {
    id: "favorites",
    title: { th: "รายการโปรด", en: "Favorites" },
    page: "favorites",
    steps: {
      th: ["กดรูปหัวใจที่แถวของเสียง หรือเลือก \"รายการโปรด\" ในเมนู …", "ดูทั้งหมดได้ที่ \"รายการโปรด\" ในแถบซ้าย"],
      en: ["Press the heart on a sound's row, or Favorite in its … menu.", "See them all under Favorites in the sidebar."],
    },
  },
  {
    id: "packs",
    title: { th: "แพ็กเสียง", en: "Sample packs" },
    page: "packs",
    steps: {
      th: ["เปิด \"แพ็กเสียง\" ในแถบซ้ายเพื่อดูปกแพ็กทั้งหมด", "กดแพ็กเพื่อดูเสียงในแพ็กนั้น หรือเตรียมทั้งแพ็กไว้ใช้ใน DAW"],
      en: ["Open Sample packs in the sidebar to see every pack cover.", "Open a pack to list its sounds, or prepare the whole pack for your DAW."],
    },
  },
  {
    id: "presets",
    title: { th: "พรีเซ็ต", en: "Presets" },
    page: "presets",
    steps: {
      th: ["เปิด \"พรีเซ็ต\" ในแถบซ้าย ค้นหาตามชื่อ แพ็ก หรือปลั๊กอิน", "ลากพรีเซ็ตเข้าโปรแกรม หรือส่งออกเป็นไฟล์"],
      en: ["Open Presets in the sidebar; search by name, pack or plugin.", "Drag a preset into your software, or export it as a file."],
    },
  },
  {
    id: "midi",
    title: { th: "ไฟล์ MIDI", en: "MIDI files" },
    page: "midi",
    steps: {
      th: ["เปิด \"MIDI\" ในแถบซ้าย ค้นหาไฟล์ MIDI และแพ็ก", "ลากไฟล์ MIDI เข้า DAW ได้เหมือนเสียง"],
      en: ["Open MIDI in the sidebar to search MIDI files and packs.", "Drag a MIDI file into your DAW like a sound."],
    },
  },
  {
    id: "projects",
    title: { th: "คลังโปรเจกต์", en: "Project Library" },
    page: "projects",
    steps: {
      th: ["เปิด \"คลังโปรเจกต์\" ในแถบซ้าย ต้องเข้าสู่ระบบก่อน", "เตรียมโปรเจกต์แล้วเปิดใน FL Studio หรือส่งออกเป็น ZIP"],
      en: ["Open Project Library in the sidebar; it needs you to sign in.", "Prepare a project, then open it in FL Studio or export it as a ZIP."],
    },
  },
  {
    id: "artists",
    title: { th: "ศิลปิน", en: "Artists" },
    page: "artists",
    steps: {
      th: ["เปิด \"ศิลปิน\" ในแถบซ้าย ดูหน้าศิลปินและคอลเลกชันแนวเสียง", "แต่ละหน้ามีเสียงเด่นและแพ็กที่เกี่ยวข้อง"],
      en: ["Open Artists in the sidebar for artist pages and sound collections.", "Each page lists signature sounds and the packs behind them."],
    },
  },
  {
    id: "stems",
    title: { th: "แยก Stems", en: "Splitting stems" },
    page: "stems",
    steps: {
      th: ["เปิด \"แยก Stems\" ในแถบซ้าย ครั้งแรกกด \"ดาวน์โหลดเอนจิน\" ครั้งเดียว", "เลือกเพลง หรือลากไฟล์มาวาง แล้วเลือก stems ที่ต้องการเก็บ", "กด \"แยกเพลง\" ระหว่างรอใช้หน้าอื่นได้ เสร็จแล้วแอปจะแจ้ง", "ใช้ได้บน Mac และ Windows 64 บิต ไฟล์ไม่ถูกอัปโหลด"],
      en: ["Open Stems in the sidebar; the first time, press Download engine once.", "Choose a song or drop a file, then pick the stems to keep.", "Press Split song; you can use other pages meanwhile and the app tells you when it is done.", "It works on Mac and 64-bit Windows; the song is not uploaded."],
    },
  },
  {
    id: "chords",
    title: { th: "คอร์ดจากเบส และคอร์ดจากเพลง", en: "Chords from bass and from songs" },
    page: "chords",
    steps: {
      th: ["เปิด \"คอร์ดจากเบส\" ในแถบซ้าย", "เลือกสไตล์ เช่น Pop, Trap หรือ Lo-fi แล้วฟังตัวอย่างในการ์ดพรีวิว", "ใน FL Studio เลือกโน้ตเบสแล้วกดคีย์ลัดของ R9 Chords เพื่อสร้างคอร์ดตามเบส", "ส่วน \"คอร์ดจากเพลง\" เลือกไฟล์เพลงเพื่อดูคอร์ดทั้งเพลง แล้วกด \"ใส่ลง FL\""],
      en: ["Open Chords from bass in the sidebar.", "Pick a style such as Pop, Trap or Lo-fi and listen in the preview card.", "In FL Studio, select bass notes and press the R9 Chords shortcut to build chords on them.", "Under chords from a song, choose a song to chart its chords, then press Put in FL."],
    },
  },
  {
    id: "fl-link",
    title: { th: "เชื่อม FL Studio (R9 Chords Link)", en: "Connecting FL Studio (R9 Chords Link)" },
    page: "chords",
    steps: {
      th: ["เปิดหน้า \"คอร์ดจากเบส\" แอปจะติดตั้งสคริปต์ R9 Chords Link ให้ FL Studio", "ใน FL Studio เปิด Options > MIDI settings แล้วเลือก R9 Chords Link ตามที่หน้าแสดง", "ถ้าขึ้นว่ารอ FL Studio ให้ปิด FL แล้วเปิดใหม่หนึ่งครั้ง"],
      en: ["Open Chords from bass: the app installs the R9 Chords Link script for FL Studio.", "In FL Studio, open Options, MIDI settings, and choose R9 Chords Link as the page shows.", "If it keeps waiting for FL Studio, restart FL once."],
    },
  },
  {
    id: "studio",
    title: { th: "AI Studio", en: "AI Studio" },
    page: "studio",
    steps: {
      th: ["เปิด \"AI Studio\" ในแถบซ้าย", "พิมพ์ว่าทำเพลงแนวไหน แอปจะจัดชุดเสียงทั้งเพลงจากคลังให้", "แท็บจับคู่: ลากเพลงของคุณมาวาง แอปวัด BPM และคีย์ในเครื่องแล้วหาเสียงที่เข้ากัน"],
      en: ["Open AI Studio in the sidebar.", "Say what you are making and it builds a whole kit from your library.", "On the match tab, drop your track: the app measures its BPM and key here and finds sounds that fit."],
    },
  },
  {
    id: "downloads",
    title: { th: "ดาวน์โหลดเพลง", en: "Downloading songs" },
    page: "downloads",
    steps: {
      th: ["เปิด \"ดาวน์โหลดเพลง\" ในแถบซ้าย ต้องเข้าสู่ระบบก่อน", "ค้นหาชื่อเพลง หรือวางลิงก์ จาก YouTube, Spotify, Deezer และอื่นๆ", "เลือกคุณภาพ FLAC, MP3 320 หรือ M4A แล้วกดดาวน์โหลด", "ดูไฟล์ที่โหลดแล้วในแท็บประวัติ"],
      en: ["Open Downloads in the sidebar; it needs you to sign in.", "Search for a song or paste a link from YouTube, Spotify, Deezer and others.", "Pick FLAC, MP3 320 or M4A and press download.", "Find saved files on the history tab."],
    },
  },
  {
    id: "settings",
    title: { th: "ตั้งค่า", en: "Settings" },
    page: "settings",
    steps: {
      th: ["เปิด \"ตั้งค่า\" ที่ล่างสุดของแถบซ้าย", "ปรับภาษา ขนาดตัวอักษร มุมมองคลังเสียง เอฟเฟกต์ และที่เก็บไฟล์", "ล้างแคชเสียงตัวอย่างได้ใน \"ล้างแคชพรีวิว\""],
      en: ["Open Settings at the bottom of the sidebar.", "Change language, text size, library view, visual effects and storage.", "Free space with Clear preview cache."],
    },
  },
  {
    id: "account",
    title: { th: "บัญชีและการเข้าสู่ระบบ", en: "Account and signing in" },
    steps: {
      th: ["กด \"เข้าสู่ระบบ\" มุมขวาบน แล้วเข้าด้วย Google", "บางอย่างต้องเข้าสู่ระบบ เช่น ฟังเสียงบนคลาวด์ ดาวน์โหลดเพลง และผู้ช่วย AI"],
      en: ["Press Sign in at the top right and continue with Google.", "Some things need you to sign in: cloud sounds, downloads and the assistant."],
    },
  },
  {
    id: "themes",
    title: { th: "ธีมและฉากเทศกาล", en: "Themes and festival scenes" },
    steps: {
      th: ["กดปุ่มจานสีบนแถบด้านบนเพื่อเลือกฉาก เช่น ทะเลยามเย็น หรือฉากเทศกาล", "ฉากเทศกาลมีเสียงบรรยากาศ เปิดปิดได้ในเมนูเดียวกัน"],
      en: ["Press the palette button on the top bar to pick a scene, such as the evening sea or a festival.", "Festival scenes have ambient sound; switch it in the same menu."],
    },
  },
  {
    id: "shortcuts",
    title: { th: "คีย์ลัด", en: "Keyboard shortcuts" },
    steps: {
      th: ["Space เล่นหรือหยุด", "/ ไปที่ช่องค้นหา", "⌘K (Ctrl+K บน Windows) เปิดแผงคำสั่ง", "⌘J (Ctrl+J บน Windows) เปิดหรือปิดผู้ช่วย", "ปิดคีย์ลัดทั้งหมดได้ในตั้งค่า"],
      en: ["Space plays or pauses.", "/ jumps to the search box.", "⌘K (Ctrl+K on Windows) opens the command palette.", "⌘J (Ctrl+J on Windows) opens or closes the assistant.", "Turn all shortcuts off in Settings."],
    },
  },
  {
    id: "assistant",
    title: { th: "ผู้ช่วย AI", en: "The assistant" },
    steps: {
      th: [
        "ถามได้ทุกเรื่อง ทั้งเพลง เสียง คีย์ คอร์ด BPM วิธีใช้แอป และเรื่องทั่วไปที่ต้องค้นเว็บ",
        "ข้อเท็จจริงมาจากแหล่งจริงเสมอ: คลังของคุณ, Deezer, หน้าเว็บที่กดเปิดดูได้, การวัดเสียงในเครื่อง หรือการคำนวณ ถ้าหาไม่เจอจะบอกว่าไม่พบ",
        "ถามคีย์หรือ BPM ของเพลง จะเทียบจากหลายแหล่งให้ การ์ดบอกว่าแหล่งไหนว่าอย่างไรและแน่ใจแค่ไหน",
        "สั่งสร้างรูปได้ เช่น ปกเพลง กดปุ่มเพื่อเริ่มสร้าง แล้วกดบันทึกรูปเพื่อเก็บเป็นไฟล์",
        "สิ่งที่เปลี่ยนข้อมูล เช่น ดาวน์โหลด ส่งคอร์ดเข้า FL หรือเพิ่มรายการโปรด ต้องกดยืนยันก่อน",
        "ลากไฟล์เพลงมาวางในแผงเพื่อวัด BPM คีย์ และความดัง ไฟล์ไม่ถูกอัปโหลด",
        "ประวัติแชตและรูปที่สร้างเก็บในเครื่องนี้ ลบได้จากปุ่มประวัติ",
      ],
      en: [
        "Ask about anything: songs, sounds, keys, chords, tempo, how to use the app, or any subject that needs a web search.",
        "Facts always come from a real source: your library, Deezer, web pages you can open, a measurement on this computer, or a calculation. When nothing is found it says so.",
        "For a song's key or BPM it compares several sources; the card shows what each one says and how sure the answer is.",
        "It can make pictures, such as cover art: press the button to start, then Save picture to keep it as a file.",
        "Anything that changes something (a download, chords into FL, a favourite) waits for you to confirm.",
        "Drop an audio file on the panel to measure its BPM, key and loudness; it is not uploaded.",
        "Conversations and the pictures made in them stay on this computer; delete them from the history button.",
      ],
    },
  },
];

export const GUIDE_IDS = GUIDE.map((g) => g.id);

export function guideTopic(id: string): GuideTopic | undefined {
  return GUIDE.find((g) => g.id === id);
}
