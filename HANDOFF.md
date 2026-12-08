# HANDOFF — R9 CLOUD v1.1.0

เอกสารส่งต่องาน อัปเดตล่าสุด: 2026-12-09 · ภาษาไทย (โค้ด/commit เป็นอังกฤษ)

## บริบทโปรเจกต์
- **แอป:** R9 CLOUD (เดิมชื่อ SampleVault) — Tauri 2 desktop
  - `src/` React/TS frontend · `src-tauri/` Rust desktop · `crates/server` axum API · `crates/library` SQLite library
  - `apps/admin-web/` Next.js App Router (Admin Web)
- **Branch:** `fix-1.0.2` (แตกจาก origin/main) · **Remote:** `https://github.com/DEVSKB666/R9-CLOUD.git`
- **Worktree:** `/Users/.../new-splice/.claude/worktrees/admin-web` (ทำงานในนี้ อย่า cd ออกไป repo หลัก)
- **VPS:** `ssh fullhd24` · production ใช้ `R9_EXISTING_SCHEMA=1` + `SAMPLEVAULT_PUBLIC_SIGNIN=1`

## สถานะ release (สำคัญที่สุดตอนนี้)
- **release ที่ live ก่อนหน้า = 1.0.1** · เรากำลังออก **v1.1.0 เป็น stable** (Lloyd อนุมัติแล้วว่าให้ไปถึง user ทุกคน)
- **tag `v1.1.0` ถูก push แล้ว** (ที่ commit `4cbe76e`, tag object `d20427c`) → Release workflow (`.github/workflows/release.yml`) กำลัง **build mac universal + Windows installer** (~14-15 นาที), เซ็น update bundle, เผยแพร่ GitHub release + `latest.json`
  - run id: `48117882687` · เช็ก: `gh run view 48117882687` หรือ `gh run watch 48117882687`
- แอปเช็ก update จาก `https://github.com/DEVSKB666/R9-CLOUD/releases/latest/download/latest.json` → **พอ build สำเร็จ user บน 1.0.1 จะเห็นปุ่ม update**
- version ในโค้ดยังเป็น `0.1.0` **โดยตั้งใจ** — `scripts/set-version.mjs` inject version จาก tag ตอน build (แก้ `package.json` + `src-tauri/tauri.conf.json`)
- **ถ้า build ล้ม:** จะไม่มี release ออก (ปลอดภัย) — อ่าน log `gh run view 48117882687 --log-failed`, แก้, แล้ว **ลบ tag เดิมก่อน tag ใหม่**: `git push origin :refs/tags/v1.1.0 && git tag -d v1.1.0`

## งานที่เสร็จแล้ว (commit บน fix-1.0.2, push แล้ว)
| commit | งาน |
|--------|-----|
| `fdfc4ef` | **A** แก้บั๊ก: ดิสก์ขึ้น 0B/จอง 10GB, เชื่อม server ไม่ได้, ไอคอนลาก DAW เป็นโลโก้เก่า, ปกแพ็กก่อนล็อกอิน, หน้าเตรียมพร้อม + What's new, ซ่อม library path เก่า (~/Music/SampleVault), SSRF guard ของ remote_image |
| `75ce2f4` | **B** Login: ดึงรูป/ชื่อ Google + จำบัญชีที่เคยเข้า (known_accounts, ไม่เก็บ token บัญชี inactive) |
| `4fb7e61` | **C.1** Presets: PluginIcon (SVG mark ของเราเอง) ในรายการ/แท็บ/รายละเอียด |
| `8d2ae84` | **F** Anti-tamper: จับ debugger/RE tool → report เงียบ → refuse-to-run + server ingest + test |
| `ae58046` | **F** Admin "App Integrity" page (Security Center tab) + แจ้ง telemetry ใน EULA 2 ภาษา |
| `4055fde` | **G** Harden bundle: ไม่มี sourcemap/console/comment ใน prod + Rust strip เดิม |
| `4cbe76e` | release notes `release-notes/v1.1.0.md` (ไทย, user-facing) |

## งานที่ค้างอยู่
- **D/E — redesign MIDI/Presets + AI Studio:** โค้ด 3 หน้านี้ (`src/pages/media/MediaCatalog.tsx`, `src/pages/studio/StudioPage.tsx`, `src/pages/artists/*`) **คุณภาพ production สูงอยู่แล้ว** (virtualized master-detail, MIDI roll A/B, FX chain, drag-to-DAW; Kit Builder + Match track + AI brief; generative art DnaRadar/SoundSculpture). **ยังไม่รื้อ** เพราะ Lloyd เลือก "ปรับใหญ่อย่างระมัดระวัง" และเขาจะเทสต์ผ่านปุ่ม update บนแอปจริง (ไม่รัน `npm run desktop`) → **ขั้นถัดไป: รอ Lloyd ชี้จุดที่อยากปรับเป็นข้อๆ แล้วแก้ตรงจุด อย่ารื้อใหญ่แบบมองไม่เห็นผล**
- **H — optimize เสถียร/เร็ว:** ยังไม่ทำ perf tuning แยก เพราะต้อง profile บนแอปจริง (ไม่ควรเดาแก้แล้วพัง)
- **tag/release:** ทำแล้ว (v1.1.0 กำลัง build) — เหลือแค่ยืนยันผล build สำเร็จ

## ปัญหา/การตัดสินใจที่ต้องรู้ (อย่าทำซ้ำผิด)
1. **ปฏิเสธ 2 เรื่อง (ห้ามทำ):**
   - **ห้าม**แคปทั้งหน้าจอ/ทุกจอผู้ใช้แบบต่อเนื่อง/เงียบ = สปายแวร์ ผิด PDPA/GDPR/พ.ร.บ.คอม — Lloyd ขอ 2 ครั้ง, ปฏิเสธทั้งคู่ ทำได้แค่ anti-tamper telemetry ที่แจ้งใน EULA (ไม่มีภาพหน้าจอ/ไฟล์)
   - **ห้าม** scrape รูปคนจริงใส่ artist ทุกคน (ข้าม guardrail `inspired`) = ละเมิดสิทธิในภาพ/ลิขสิทธิ์รูป — ทำได้แค่รูป `official` ที่เจ้าของยืนยันสิทธิ + generative art สำหรับ `inspired` (มีอยู่แล้ว)
2. **Obfuscate:** Lloyd ตัดสินใจ **คงระดับ hardening ปัจจุบัน ไม่ใส่ JS obfuscation หนัก** (ขัดเป้า speed/stability + Tauri JS ไม่เสิร์ฟสาธารณะ) — ดู memory `web-obfuscation-decision`
3. **Server migration:** `new()` ใน `crates/server/src/lib.rs` รัน migration ทุกครั้งแบบ idempotent (`CREATE TABLE IF NOT EXISTS`, `ALTER TABLE ADD COLUMN` ใน loop ที่เช็ก `missing_column`) → **ไม่ต้อง apply มือบน prod** (ตาราง `tamper_events`, คอลัมน์ `users.display_name/avatar_url` เพิ่มอัตโนมัติ)
4. **Privacy:** server **ไม่เก็บ IP ดิบ** — เก็บ `ip_hash` ผ่าน `client_info(&s,&headers)` + country จาก `cf-ipcountry` เท่านั้น
5. **Commit:** guard บล็อก `Co-Authored-By` email trailer → **ห้ามใส่** · ลงท้าย "🤖 Generated with Claude Code" · **อย่า push main / force-push / merge โดยไม่ขออนุมัติ**
6. **อย่ารัน `npm run desktop` หรือ cargo run เอง** — ชนกับ Lloyd ที่ port 1420 + build lock (memory `dont-launch-desktop-myself`)

## ไฟล์หลักที่แก้ (ตาม workstream)
- **A:** `crates/library/src/library.rs` (free_space_near), `crates/library/src/relocate.rs`, `src-tauri/src/legacy.rs` (stale_music_dir), `src-tauri/src/main.rs`, `src-tauri/src/drive.rs` (SyncProgress), `crates/server/src/{sources,covers,security_tests}.rs`, `src-tauri/src/{presets,artwork}.rs`, `src/launch/*` (useBootTasks, LaunchScreen, Boot, checks, members, launch.css), `src-tauri/icons/drag.png`, `src/assets/brand/r9-app.webp`
- **B:** `crates/server/src/{vps_auth,lib,routes}.rs`, `src-tauri/src/accounts.rs` (ใหม่), `src-tauri/src/main.rs`, `src/lib/types.ts`, `src/components/ui/Avatar.tsx` (ใหม่), `src/pages/auth/SignIn.tsx`, `src/app/App.tsx`, `src/styles/{app,night}.css`
- **C.1:** `src/pages/media/PluginIcon.tsx` (ใหม่), `src/pages/media/MediaCatalog.tsx`, `src/styles/app.css`
- **F:** `src-tauri/src/integrity.rs` (ใหม่), `src-tauri/src/main.rs`, `src-tauri/src/updates.rs` (install_id → pub(crate)), `src-tauri/Cargo.toml` (libc), `crates/server/src/lib.rs` (tamper_events + route), `crates/server/src/app_updates.rs` (tamper + integrity handlers), `crates/server/src/admin_module_tests.rs` (test), `apps/admin-web/src/app/(admin)/security/page.tsx` (App Integrity tab), `src-tauri/windows/EULA.txt`
- **G:** `vite.config.ts` (mode-aware esbuild.drop + sourcemap:false)

## การ detect ของ F (รายละเอียดเทคนิค)
- `src-tauri/src/integrity.rs`: Windows `IsDebuggerPresent` (FFI ดิบ ไม่ใช้ windows crate); macOS อ่าน `P_TRACED` (0x800) จาก `p_flag` i32 ที่ byte offset 32 ของ kinfo_proc ผ่าน sysctl (libc 0.2 ไม่ export struct นี้); scan ชื่อโปรเซส x64dbg/ida/ghidra/frida/... ผ่าน tasklist(win)/ps(unix)
- `start()` ทำงานเฉพาะ release build (debug ข้าม), loop ทุก 45s, report ครั้งเดียวต่อ kind, refuse-to-run เฉพาะเมื่อเจอ debugger (ไม่ใช่แค่ tool)
- server: `POST /v1/desktop/tamper` (public) + `GET /v1/admin/integrity` (Staff<perm::Read>)

## ข้อมูลที่แอปเก็บฝั่งผู้ใช้ (Lloyd ขอให้สรุป — ส่งแล้ว)
เดิม: catalog SQLite, ปกแพ็ก, รูปศิลปิน official, waveform, preview cache, presets, โมเดล AI, library settings, **OAuth token ใน Keychain เท่านั้น**
เพิ่มรอบนี้: `known_accounts` (อีเมล+ชื่อ+URL รูป, สูงสุด 8, ไม่เก็บ token บัญชี inactive) + ไฟล์ avatar cache, `install-id` (UUID สุ่ม สำหรับ update/anti-tamper), `whats_new_seen`, ค่า `minFreeGb`/reserve, local image cache

## ขั้นตอนถัดไป (เรียงตามลำดับ)
1. **รอ build v1.1.0 เสร็จ** (`gh run view 48117882687`) → ยืนยัน release + latest.json ออก → บอก Lloyd กด update เทสต์
2. ถ้า build ล้ม: อ่าน `gh run view 48117882687 --log-failed`, แก้บน fix-1.0.2, ลบ tag เดิม, tag+push ใหม่
3. รับ feedback D/E จาก Lloyd (จุดที่อยากให้สวย/สะดวกขึ้น) → แก้ที่ชั้น CSS/visual เป็นหลัก กัน regression → verify → commit
4. (ถ้าต้องการ) merge fix-1.0.2 → main ผ่าน PR เพื่อ record ให้ตรง (ขออนุมัติก่อน merge)

## คำสั่ง verify (ก่อน commit ทุกก้อน)
```bash
# จาก worktree root
npx tsc -b && npx vitest run                 # frontend: 386/386 ควรผ่าน
cargo test -p r9-cloud-server                 # 211/211
cargo test -p r9-cloud --bin r9-cloud
cargo test -p r9-cloud-library
cargo clippy --locked -- -D clippy::correctness -D clippy::suspicious   # CI gate
npm run build                                 # prod web build (ยืนยัน dist ไม่มี *.map, console.log=0)
# admin-web
cd apps/admin-web && npm run typecheck && npx vitest run && npx eslint "src/**"
```
สถานะล่าสุด: ทุกอย่างผ่าน (frontend 386/386, server 211/211, clippy ผ่าน, build เขียว, working tree สะอาด)
