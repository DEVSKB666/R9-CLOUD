# R9-CLOUD Admin Web: Deployment

เป้าหมายคือ `https://admin.r9clubradio.com` บน VPS เดิม ในโปรเจกต์ compose `samplevault-owner` ที่ `/home/ubuntu/samplevault/owner-pilot`

> ทุกขั้นที่มี **[อนุมัติ]** ต้องให้ Lloyd อนุมัติหรือทำเอง ห้ามข้าม
> ห้ามแตะ site อื่นบน VPS (fullhd-24.com, 28-hd.com, x-ui/xray, umami, 9router) และห้ามใช้ `docker system prune` หรือ `compose down -v`

## ภาพรวม

| ส่วน | ที่อยู่ |
|---|---|
| Image | `ghcr.io/devskb666/r9-cloud-admin:<sha>` (build บน GitHub Actions ไม่ build บน VPS) |
| Service | `admin` ใน `deploy/owner-pilot.compose.yaml` อยู่ใน profile `admin` (`up` ปกติไม่ start ตัวนี้) |
| Port | `127.0.0.1:58799 → 3000` เข้าจากภายนอกได้ทาง Cloudflare Tunnel เท่านั้น |
| Env | `owner-pilot/admin.env` (ไม่ commit) |
| คุยกับ Core | `http://api:8787` บน network ของ compose ไม่ผ่าน Cloudflare |
| Deploy | `ssh … "admin <sha>"` → `/usr/local/bin/r9-deploy` → pull, health check และ rollback อัตโนมัติ |

## ขั้นตอนครั้งแรก

### 1. Schema บน production [อนุมัติ]

production รันด้วย `SAMPLEVAULT_EXISTING_SCHEMA=1` server จึงไม่สร้างตารางเอง และจะไม่ start ถ้ายังไม่มี schema 017–019 (ทำให้ r9-deploy rollback ให้อัตโนมัติ) **ต้องลง schema ก่อน deploy server รุ่นใหม่**

`deploy/admin-postgres.sql`:
- สร้างจาก `samplevault-server --admin-postgres-sql`
- มี test คอยตรวจว่าไฟล์ตรงกับ generator เสมอ และไม่มีคำสั่ง `DROP`, `TRUNCATE`, `DELETE FROM`, `ALTER COLUMN` หรือ `RENAME`
- อยู่ใน `BEGIN/COMMIT` เดียว รันซ้ำได้ (CI รันสองรอบทุก PR)
- เนื้อหา:
  - `CREATE TABLE IF NOT EXISTS` ของ 017–019
  - `ADD COLUMN IF NOT EXISTS` ของ `login_sessions`, `login_flows` และ `login_tickets`
  - trigger ของ `admin_events`
  - trigger ที่ทำให้ `audit_log` แก้ไขไม่ได้

```bash
# บน VPS
cd /home/ubuntu/samplevault/owner-pilot
# 1) snapshot ก่อน (restic ตัวเดียวกับ backup timer)
sudo systemctl start samplevault-catalog-backup.service && systemctl status samplevault-catalog-backup.service --no-pager
# 2) apply ในฐานะเจ้าของ schema (samplevault_app เป็นเจ้าของ public จึงไม่ต้อง GRANT)
sudo docker exec -i samplevault-owner-postgres-1 \
  psql -v ON_ERROR_STOP=1 -U samplevault_app -d samplevault < deploy/admin-postgres.sql
# 3) ตรวจ
sudo docker exec samplevault-owner-postgres-1 psql -U samplevault_app -d samplevault -c \
  "SELECT to_regclass('admin_members'), to_regclass('admin_events'), to_regclass('app_settings'), to_regclass('backup_runs');"
```

**Rollback:**
- ทุกอย่างเป็น additive server รุ่นเก่าไม่อ่านตารางใหม่ จึงไม่ต้องลบอะไร
- ถ้าจำเป็นต้องถอนจริงๆ ให้ restore จาก snapshot ในข้อ 1 ห้าม DROP ด้วยมือ

### 2. Env ของ Core API [อนุมัติ]

เพิ่มลงในไฟล์ env ของ api (ไฟล์ที่ `SAMPLEVAULT_OWNER_ENV` ชี้อยู่):

| ตัวแปร | ค่า | จำเป็น |
|---|---|---|
| `ADMIN_WEB_CALLBACK_URL` | `https://admin.r9clubradio.com/api/auth/callback` | ใช่ ถ้าไม่ตั้ง เว็บจะ sign-in ไม่ได้ (desktop ไม่กระทบ) |
| `MEDIA_INTERNAL_URL` | `http://media:8788` | แนะนำ ถ้าไม่ตั้ง สถานะ media ใน Monitoring จะเป็น "ไม่ทราบ" |
| `ADMIN_EXPECTED_SERVICES` | `api,media,media-worker,import-worker,catalog-preview-worker,cover-worker,derive-worker,waveform-worker` (เฉพาะตัวที่รันจริง) | แนะนำ ค่าตั้งต้นคือ `api` อย่างเดียว ตัวที่อยู่ในลิสต์แต่ไม่มี heartbeat จะแสดงเป็น offline |
| `ADMIN_DISCORD_WEBHOOK_URL` | webhook URL | ไม่จำเป็น ถ้าไม่ตั้งจะไม่ส่งแจ้งเตือนไป Discord |
| `RELEASES_ADMIN_TOKEN` | fine-grained PAT ที่มีสิทธิ์ `contents: write` เฉพาะ repo releases | ไม่จำเป็น ถ้าไม่ตั้ง หน้า Releases จะอ่านได้อย่างเดียว |
| `RELEASES_REPO` | `DEVSKB666/R9-CLOUD-releases` | ไม่จำเป็น (ค่าตั้งต้น) |

- **Google OAuth:** ไม่ต้องเพิ่ม redirect URI เพราะ Google redirect กลับมาที่ callback เดิมของ Core จากนั้น Core จึงส่งต่อไปที่ `ADMIN_WEB_CALLBACK_URL`
- **ลำดับ:** deploy server รุ่นนี้ตาม flow ปกติ (`server.yml`) หลังทำข้อ 1 เสร็จแล้วเท่านั้น

### 3. `admin.env` [อนุมัติ]

```bash
cd /home/ubuntu/samplevault/owner-pilot
sudo install -m 600 -o root -g root /dev/null admin.env
sudo tee admin.env >/dev/null <<EOF
CORE_API_INTERNAL_URL=http://api:8787
ADMIN_PUBLIC_URL=https://admin.r9clubradio.com
ADMIN_SESSION_SECRET=$(openssl rand -base64 48)
EOF
```

- ถ้าเปลี่ยน `ADMIN_SESSION_SECRET` ทุกคนจะถูก sign out
- ห้ามใส่ secret ตัวอื่นในไฟล์นี้ เพราะ Admin Web ไม่ต้องใช้

### 4. ติดตั้ง `r9-deploy` ฉบับใหม่ [อนุมัติ]

ฉบับใหม่เพิ่มคำสั่ง `admin <sha>` ส่วนเส้นทาง `<sha>` ของ server ยังทำงานเหมือนเดิมทุกบรรทัด

```bash
# จากเครื่องที่มี repo (หรือ scp ไฟล์ขึ้นไป)
scp deploy/r9-deploy.sh ubuntu@<vps>:/tmp/r9-deploy
ssh ubuntu@<vps> 'sudo cp /usr/local/bin/r9-deploy /usr/local/bin/r9-deploy.bak && sudo install -m 755 /tmp/r9-deploy /usr/local/bin/r9-deploy && bash -n /usr/local/bin/r9-deploy && echo ok'
```

copy `deploy/owner-pilot.compose.yaml` ฉบับใหม่ (ที่มี service `admin`) ไปที่ `owner-pilot/deploy/` ด้วย ตรวจด้วยคำสั่งนี้:

```bash
cd /home/ubuntu/samplevault/owner-pilot/deploy
sudo docker compose --env-file ../pilot-runtime.env -f owner-pilot.compose.yaml --profile admin config --services
```

**Rollback:** `sudo mv /usr/local/bin/r9-deploy.bak /usr/local/bin/r9-deploy`

### 5. Cloudflare Tunnel ingress [อนุมัติ]

ใน Cloudflare Zero Trust ให้เพิ่ม Public Hostname ใน tunnel ตัวเดียวกับ api และ media:

| Hostname | Service |
|---|---|
| `admin.r9clubradio.com` | `http://samplevault-owner-admin-1:3000` |

- container `tunnel` อยู่ network `outbound` เดียวกับ `admin` จึงเรียกด้วยชื่อ container ได้
- ไม่ต้องตั้งอะไรเพิ่มให้ SSE เพราะ BFF ส่ง `no-transform` และ `X-Accel-Buffering: no` อยู่แล้ว
- **แนะนำอย่างยิ่ง:** เพิ่ม Cloudflare Access policy ให้เฉพาะอีเมลของทีมผ่านได้ เป็นชั้นป้องกันอีกชั้นก่อนหน้า sign-in

### 6. ตัวแปรของ GitHub repo

| ชนิด | ชื่อ | ค่า |
|---|---|---|
| Variable | `ADMIN_MEDIA_ORIGINS` | origin ของ preview CDN และ R2 ที่ต้องเล่นเสียงหรือแสดงรูป คั่นด้วยช่องว่าง เช่น `https://cloud.r9clubradio.com https://<account>.r2.cloudflarestorage.com` (ฝังใน CSP ตอน build) |
| Variable | `ADMIN_WEB_DEPLOY` | `true` หลังทำข้อ 1–5 เสร็จ (ก่อนหน้านั้น workflow จะ push image อย่างเดียว) |
| Secret | `VPS_DEPLOY_KEY`, `VPS_KNOWN_HOSTS` | ใช้ชุดเดิมของ server deploy |

### 7. Deploy ครั้งแรก

- merge เข้า `main` (หรือ `workflow_dispatch` ที่ `Admin Web`)
- workflow จะรัน check → e2e → build/push → deploy
- r9-deploy ทำตามลำดับนี้:
  1. pull image
  2. เขียน `SAMPLEVAULT_ADMIN_IMAGE` ลงใน `pilot-runtime.env`
  3. `compose --profile admin up -d admin`
  4. รอให้ health เป็น healthy และ `curl 127.0.0.1:58799/api/health` ผ่าน (สูงสุด 2 นาที)
  5. ถ้าไม่ผ่าน จะกลับไปใช้ image ก่อนหน้า หรือหยุด service ถ้าเป็นการ deploy ครั้งแรก

### 8. ตรวจหลัง deploy (ทำบน VPS เอง)

```bash
sudo docker ps --filter name=samplevault-owner-admin-1 --format '{{.Status}}'
sudo docker logs --tail 50 samplevault-owner-admin-1
curl -fsS http://127.0.0.1:58799/api/health
curl -sI http://127.0.0.1:58799/users | grep -i '^location'   # → /login?next=%2Fusers
```

ตรวจจากเครื่องบ้าน (Cloudflare อาจตอบ 403 กับ IP ของ GitHub runner):
- [ ] sign-in ด้วย Google ด้วยบัญชี Owner แล้วได้หน้า Overview
- [ ] จุดสถานะ realtime บน topbar เป็น "live" และเมื่อแก้ settings แท็บอื่นเห็นการเปลี่ยนแปลงทันที
- [ ] หน้า Monitoring แสดง service ครบตาม `ADMIN_EXPECTED_SERVICES`
- [ ] เพิ่ม staff ใหม่ด้วย role viewer แล้ว sign-in ด้วยบัญชีนั้นได้ แต่แก้อะไรไม่ได้
- [ ] desktop (`npm run desktop`): sign-in, เล่นเสียง, cover และ Owner console เดิมยังทำงาน

## Deploy ครั้งต่อไป

push ที่แก้ `apps/admin-web/**` เข้า `main` แล้ว workflow จะ deploy ให้เอง โดย server กับ admin deploy แยกกัน

## Rollback

| สถานการณ์ | วิธี |
|---|---|
| image ใหม่ health ไม่ผ่าน | r9-deploy rollback ให้อัตโนมัติ |
| ต้องการย้อนไป image ที่ระบุ | `ssh … "admin <sha เก่า>"` ด้วย deploy key หรือ re-run workflow ของ commit นั้น |
| ปิด Admin Web ชั่วคราว | `cd owner-pilot/deploy && sudo docker compose --env-file ../pilot-runtime.env -f owner-pilot.compose.yaml --profile admin stop admin` แล้วลบ Public Hostname ใน tunnel |
| ปัญหาที่ Core | deploy server รุ่นก่อนหน้า schema ใหม่ไม่กระทบรุ่นเก่า |

desktop และ Owner console เดิมไม่พึ่ง Admin Web จึงยังใช้งานได้ระหว่าง rollback

## Backup และ restore

- **`deploy/backup-production.sh`:**
  - บันทึกทุกรอบลง `backup_runs` (หน้า Backups อ่านจากตารางนี้)
  - ถ้ายังไม่มีตาราง จะพิมพ์คำเตือน แต่ backup ยังทำงานตามปกติ
- **Restore ทำบนเซิร์ฟเวอร์เท่านั้น:**
  1. ในเว็บ กด "ขอ restore" (ต้องมี `backups.restore` และยืนยัน MFA) เพื่อบันทึกคำขอและเหตุผลลง audit
  2. หยุด writer ทุกตัว: `compose stop api worker import derive covers waveforms catalog-previews`
  3. `restic restore <snapshot>` ไปไว้ที่ไดเรกทอรีชั่วคราว แล้วใช้ `pg_restore` ไปยังฐานข้อมูลใหม่เพื่อตรวจก่อน
  4. สลับฐานข้อมูลหลังตรวจเสร็จ แล้ว start service ทั้งหมด

## ตัวอย่าง nginx (ถ้าไม่ใช้ Cloudflare Tunnel)

```nginx
server {
  listen 443 ssl http2;
  server_name admin.r9clubradio.com;
  # ssl_certificate ...;

  location /api/realtime {
    proxy_pass http://127.0.0.1:58799;
    proxy_http_version 1.1;
    proxy_set_header Connection "";
    proxy_buffering off;
    proxy_cache off;
    proxy_read_timeout 1h;
    proxy_set_header Host $host;
    proxy_set_header CF-Connecting-IP $remote_addr;
  }
  location / {
    proxy_pass http://127.0.0.1:58799;
    proxy_http_version 1.1;
    proxy_set_header Host $host;
    proxy_set_header CF-Connecting-IP $remote_addr;
    proxy_set_header X-Forwarded-Proto https;
  }
}
```

**ข้อควรระวัง:** ถ้าใช้ nginx แทน tunnel ต้องตั้ง `CF-Connecting-IP` ทับทุกครั้งเหมือนตัวอย่าง ไม่อย่างนั้นผู้ใช้จะปลอมค่าเพื่อหลบ rate limit ได้ (ดู ADMIN_SECURITY.md)

## ทดสอบ local โดยไม่ต้องใช้ Docker

```bash
cargo build -p samplevault-server
cd apps/admin-web && npm ci && npm run build
npx playwright install chromium   # ~600 MB, ลบได้ด้วย npx playwright uninstall --all
npm run e2e                        # Core 8797 (SQLite ชั่วคราว) + next start 3100
```

ส่วน Postgres และ Docker image ตรวจใน CI (job `admin-postgres` ใน `ci.yml` และ workflow `admin-web.yml`)
