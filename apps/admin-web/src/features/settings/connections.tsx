"use client";

import { useQuery } from "@tanstack/react-query";
import { Check, ChevronRight, ExternalLink, Folder, FolderOpen, Link2 } from "lucide-react";
import Link from "next/link";
import { useState } from "react";
import { BrandIcon, type Brand } from "@/components/brand-icon";
import { useConfirm } from "@/components/confirm";
import { Mono, QueryError } from "@/components/page";
import { StatusBadge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Field, Input } from "@/components/ui/field";
import { Panel, Skeleton } from "@/components/ui/panel";
import { api } from "@/lib/api";
import { formatNumber } from "@/lib/format";
import { useAction } from "@/lib/mutate";
import { keys } from "@/lib/realtime/handlers";

/** A service card: logo, name, what it is for, its state, then its controls. */
export function ServiceCard({ brand, name, purpose, connected, warning, children }: { brand: Brand; name: string; purpose: string; connected: boolean; warning?: string; children?: React.ReactNode }) {
  return (
    <Panel>
      <div className="flex items-start gap-3 p-4">
        <span className="grid size-10 shrink-0 place-items-center rounded-[10px] border border-border bg-surface-2">
          <BrandIcon brand={brand} size={20} />
        </span>
        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-center gap-2">
            <h3 className="text-[15px] font-semibold">{name}</h3>
            {warning ? <StatusBadge tone="warning" label={warning} /> : connected ? <StatusBadge tone="success" label="เชื่อมแล้ว" /> : <StatusBadge tone="neutral" label="ยังไม่เชื่อม" />}
          </div>
          <p className="mt-0.5 text-[13px] text-muted">{purpose}</p>
        </div>
      </div>
      {children ? <div className="border-t border-border p-4">{children}</div> : null}
    </Panel>
  );
}

/* ---------- Google Drive ---------- */

interface DriveConnection {
  configured: boolean;
  clientId: string;
  clientSource: string;
  connected: boolean;
  reauthorizationRequired: boolean;
  source: string;
  scopes: string[];
}

export function DriveCard({ editable }: { editable: boolean }) {
  const confirm = useConfirm();
  const q = useQuery({ queryKey: [...keys.sources, "drive"], queryFn: () => api<DriveConnection>("v1/admin/drive/connection") });
  const connect = useAction(() => api<{ url: string }>("v1/admin/drive/oauth/start", { method: "POST" }), { success: "เปิดหน้ายืนยันของ Google ในแท็บใหม่แล้ว" });
  const disconnect = useAction(() => api("v1/admin/drive/disconnect", { method: "POST" }), { success: "ตัดการเชื่อม Drive แล้ว", invalidate: [keys.sources] });
  const d = q.data;
  if (q.error) return <Panel><QueryError error={q.error} retry={() => void q.refetch()} /></Panel>;
  if (!d) return <Skeleton className="h-40" />;
  return (
    <ServiceCard brand="googledrive" name="Google Drive" purpose="ที่เก็บไฟล์เสียงต้นฉบับ worker สแกนโฟลเดอร์และนำเข้าเป็นแพ็ก" connected={d.connected} warning={d.connected && d.reauthorizationRequired ? "ต้องยืนยันสิทธิ์ใหม่" : undefined}>
      <dl className="grid gap-3 text-[13px] sm:grid-cols-2">
        <div>
          <dt className="text-muted">OAuth client</dt>
          <dd className="truncate">{d.configured ? <Mono>{d.clientId}</Mono> : "ยังไม่ได้ตั้ง"} <span className="text-muted">({d.clientSource})</span></dd>
        </div>
        <div>
          <dt className="text-muted">ที่มาของสิทธิ์</dt>
          <dd>{d.source || "–"}</dd>
        </div>
      </dl>
      <div className="mt-4 flex flex-wrap items-center gap-2">
        {editable ? (
          <>
            <Button
              variant="primary"
              disabled={!d.configured}
              loading={connect.isPending}
              onClick={() => connect.mutate(undefined, { onSuccess: (r) => void window.open(r.url, "_blank", "noopener,noreferrer") })}
            >
              <Link2 /> {d.connected ? "ยืนยันสิทธิ์ใหม่" : "เชื่อม Google Drive"}
            </Button>
            {d.connected ? (
              <Button
                variant="ghost"
                onClick={() =>
                  confirm.ask(
                    { title: "ตัดการเชื่อม Google Drive", description: "worker จะหยุดสแกนและนำเข้าจนกว่าจะเชื่อมใหม่ เสียงที่เผยแพร่แล้วยังฟังได้ถ้ามี preview", confirmLabel: "ตัดการเชื่อม", destructive: true },
                    () => disconnect.mutateAsync(undefined).then(() => undefined),
                  )
                }
              >
                ตัดการเชื่อม
              </Button>
            ) : null}
          </>
        ) : null}
        <Link href="/sources" className="ml-auto inline-flex items-center gap-1 text-[13px] text-muted hover:text-fg">
          จัดการโฟลเดอร์ <ExternalLink className="size-3.5" />
        </Link>
      </div>
      <p className="mt-3 text-[12px] text-subtle">OAuth client secret ตั้งจาก env บนเซิร์ฟเวอร์เท่านั้น เว็บนี้ไม่รับความลับนี้</p>
    </ServiceCard>
  );
}

/* ---------- Project Library storage folder ---------- */

interface DriveFolder {
  id: string;
  name: string;
}

/** Pick the Google Drive folder that uploaded project ZIPs are stored in.
 *  Browses folders starting at My Drive; the chosen id is saved server-side. */
export function ProjectFolderCard({ editable }: { editable: boolean }) {
  const [stack, setStack] = useState<DriveFolder[]>([{ id: "root", name: "ไดรฟ์ของฉัน" }]);
  const here = stack[stack.length - 1] ?? { id: "root", name: "ไดรฟ์ของฉัน" };
  const saved = useQuery({ queryKey: ["project-folder"], queryFn: () => api<{ folderId: string }>("v1/admin/settings/project-folder") });
  const list = useQuery({
    queryKey: ["project-folder", "list", here.id],
    queryFn: () => api<{ folders: DriveFolder[] }>(`v1/admin/drive/folders?parent=${encodeURIComponent(here.id)}`),
  });
  const save = useAction((f: DriveFolder) => api("v1/admin/settings/project-folder", { method: "PUT", body: { folderId: f.id, folderName: f.name } }), {
    success: "ตั้งโฟลเดอร์ปลายทางแล้ว",
    invalidate: [["project-folder"]],
  });
  const savedId = saved.data?.folderId ?? "";

  return (
    <ServiceCard
      brand="googledrive"
      name="โฟลเดอร์เก็บโปรเจกต์ (Google Drive)"
      purpose="ไฟล์ ZIP ของโปรเจกต์ที่อัปโหลดจะถูกเก็บในโฟลเดอร์นี้บน Google Drive"
      connected={!!savedId}
    >
      {list.error ? (
        <QueryError error={list.error} retry={() => void list.refetch()} />
      ) : (
        <>
          <div className="flex flex-wrap items-center gap-1 text-[13px] text-muted">
            {stack.map((f, i) => (
              <span key={f.id} className="inline-flex items-center gap-1">
                {i > 0 ? <ChevronRight className="size-3.5 text-subtle" /> : null}
                <button
                  type="button"
                  className="rounded px-1 hover:text-fg disabled:hover:text-muted"
                  disabled={i === stack.length - 1}
                  onClick={() => setStack((s) => s.slice(0, i + 1))}
                >
                  {f.name}
                </button>
              </span>
            ))}
          </div>

          <div className="mt-3 max-h-64 overflow-auto rounded-[var(--radius-panel)] border border-border">
            {list.isPending ? (
              <div className="grid gap-px">
                <Skeleton className="h-11" />
                <Skeleton className="h-11" />
                <Skeleton className="h-11" />
              </div>
            ) : (list.data?.folders.length ?? 0) === 0 ? (
              <p className="p-4 text-[13px] text-muted">ไม่มีโฟลเดอร์ย่อยที่นี่ — เลือกโฟลเดอร์ปัจจุบันด้วยปุ่มด้านล่าง หรือสร้างโฟลเดอร์ใน Google Drive ก่อน</p>
            ) : (
              <ul className="divide-y divide-border">
                {list.data?.folders.map((f) => {
                  const isSaved = f.id === savedId;
                  return (
                    <li key={f.id} className="flex items-center gap-3 px-3 py-2">
                      <Folder className="size-4 shrink-0 text-subtle" />
                      <span className="min-w-0 flex-1 truncate text-sm">{f.name}</span>
                      {isSaved ? <StatusBadge tone="success" label="ปลายทางปัจจุบัน" /> : null}
                      <Button variant="ghost" onClick={() => setStack((s) => [...s, f])}>
                        <FolderOpen /> เปิด
                      </Button>
                      {editable ? (
                        <Button variant={isSaved ? "ghost" : "secondary"} loading={save.isPending} disabled={isSaved} onClick={() => save.mutate(f)}>
                          {isSaved ? <Check /> : null} เลือก
                        </Button>
                      ) : null}
                    </li>
                  );
                })}
              </ul>
            )}
          </div>

          {here.id !== "root" && editable ? (
            <div className="mt-3 flex justify-end">
              <Button variant="secondary" loading={save.isPending} disabled={here.id === savedId} onClick={() => save.mutate(here)}>
                {here.id === savedId ? <Check /> : null} เลือกโฟลเดอร์ “{here.name}” นี้
              </Button>
            </div>
          ) : null}

          <p className="mt-3 text-[12px] text-subtle">
            {savedId ? <>ปลายทางปัจจุบัน: <Mono>{savedId}</Mono></> : "ยังไม่ได้เลือกโฟลเดอร์ — ต้องเลือกก่อนจึงจะอัปโหลดโปรเจกต์ได้"}
          </p>
        </>
      )}
    </ServiceCard>
  );
}

/* ---------- Serper (web image search for covers) ---------- */

export function SerperCard({ editable }: { editable: boolean }) {
  const [key, setKey] = useState("");
  const q = useQuery({ queryKey: [...keys.packs, "covers"], queryFn: () => api<{ configured: boolean; dailyLimit: number; provider: string }>("v1/admin/cover-search") });
  const save = useAction((apiKey: string) => api("v1/admin/cover-search", { method: "POST", body: { apiKey } }), { success: "บันทึก Serper key แล้ว", invalidate: [keys.packs] });
  const d = q.data;
  if (q.error) return <Panel><QueryError error={q.error} retry={() => void q.refetch()} /></Panel>;
  if (!d) return <Skeleton className="h-40" />;
  return (
    <ServiceCard brand="google" name="Serper (Google Images)" purpose={`ค้นปกแพ็กจากเว็บ แล้วให้ AI เลือกรูปที่ใช่ ค้นได้วันละ ${formatNumber(d.dailyLimit)} แพ็ก`} connected={d.configured}>
      {editable ? (
        <form
          className="flex flex-wrap items-end gap-2"
          onSubmit={(e) => {
            e.preventDefault();
            save.mutate(key.trim(), { onSuccess: () => setKey("") });
          }}
        >
          <Field label={d.configured ? "เปลี่ยน API key" : "API key จาก serper.dev"} htmlFor="serper" hint="เก็บเข้ารหัสบนเซิร์ฟเวอร์ แสดงกลับไม่ได้" className="min-w-64 flex-1">
            <Input id="serper" type="password" autoComplete="off" value={key} onChange={(e) => setKey(e.target.value)} placeholder={d.configured ? "ตั้งไว้แล้ว วางใหม่เพื่อเปลี่ยน" : "วาง key ที่นี่"} />
          </Field>
          <Button type="submit" variant="primary" disabled={key.trim().length < 16} loading={save.isPending}>
            บันทึก key
          </Button>
        </form>
      ) : (
        <p className="text-[13px] text-muted">ต้องมีสิทธิ์ตั้งค่าระบบจึงจะเปลี่ยน key ได้</p>
      )}
    </ServiceCard>
  );
}

/* ---------- Cloudflare ---------- */

export function CloudflareCard({ editable }: { editable: boolean }) {
  const [token, setToken] = useState("");
  const [zone, setZone] = useState("");
  const q = useQuery({ queryKey: ["server"], queryFn: () => api<{ cloudflare: { configured: boolean; error: string } }>("v1/admin/server") });
  const save = useAction((body: { token: string; zoneId: string }) => api<{ configured: boolean }>("v1/admin/connections/cloudflare", { method: "PUT", body }), {
    success: (r) => (r.configured ? "บันทึก Cloudflare token แล้ว ข้อมูลจะขึ้นในหน้า Server ภายใน 1 นาที" : "ลบ Cloudflare token แล้ว"),
    invalidate: [["server"]],
  });
  const cf = q.data?.cloudflare;
  if (q.error) return <Panel><QueryError error={q.error} retry={() => void q.refetch()} /></Panel>;
  if (!cf) return <Skeleton className="h-40" />;
  return (
    <ServiceCard brand="cloudflare" name="Cloudflare Analytics" purpose="ดู cache hit, bandwidth, ประเทศ และ error ของ CDN ในหน้า Server ใช้ token แบบอ่านอย่างเดียว (Account Analytics: Read)" connected={cf.configured} warning={cf.error || undefined}>
      {editable ? (
        <form
          className="flex flex-wrap items-end gap-2"
          onSubmit={(e) => {
            e.preventDefault();
            save.mutate({ token: token.trim(), zoneId: zone.trim() }, { onSuccess: () => { setToken(""); setZone(""); } });
          }}
        >
          <Field label="API token" htmlFor="cf-token" hint="เก็บเข้ารหัสบนเซิร์ฟเวอร์ แสดงกลับไม่ได้" className="min-w-56 flex-1">
            <Input id="cf-token" type="password" autoComplete="off" value={token} onChange={(e) => setToken(e.target.value)} placeholder={cf.configured ? "ตั้งไว้แล้ว วางใหม่เพื่อเปลี่ยน" : "วาง token ที่นี่"} />
          </Field>
          <Field label="Zone ID" htmlFor="cf-zone" hint="32 ตัวอักษร จากหน้า Overview ของโดเมน" className="min-w-56 flex-1">
            <Input id="cf-zone" autoComplete="off" value={zone} onChange={(e) => setZone(e.target.value)} className="num" />
          </Field>
          <Button type="submit" variant="primary" disabled={token.trim().length < 30 || zone.trim().length !== 32} loading={save.isPending}>
            บันทึก
          </Button>
          {cf.configured ? (
            <Button variant="ghost" loading={save.isPending} onClick={() => save.mutate({ token: "", zoneId: "" })}>
              ลบ token
            </Button>
          ) : null}
        </form>
      ) : (
        <p className="text-[13px] text-muted">ต้องมีสิทธิ์ตั้งค่าระบบจึงจะเปลี่ยน token ได้</p>
      )}
    </ServiceCard>
  );
}

/* ---------- Discord ---------- */

export function DiscordCard({ configured, source, editable }: { configured: boolean; source: "admin" | "env" | null; editable: boolean }) {
  const [url, setUrl] = useState("");
  const save = useAction((value: string) => api("v1/admin/notifications/discord", { method: "PUT", body: { url: value } }), { success: "บันทึก Discord แล้ว (ส่งข้อความทดสอบไปให้แล้ว)", invalidate: [keys.settings] });
  const remove = useAction(() => api("v1/admin/notifications/discord", { method: "PUT", body: { url: "" } }), { success: "ลบ webhook แล้ว", invalidate: [keys.settings] });
  const test = useAction(() => api("v1/admin/notifications/discord/test", { method: "POST" }), { success: "ส่งข้อความทดสอบไป Discord แล้ว" });
  return (
    <ServiceCard
      brand="discord"
      name="Discord"
      purpose={configured ? (source === "env" ? "ส่งการแจ้งเตือนเข้าช่อง Discord (ใช้ webhook จาก env บนเซิร์ฟเวอร์)" : "ส่งการแจ้งเตือนเข้าช่อง Discord webhook ถูกเข้ารหัสเก็บบนเซิร์ฟเวอร์") : "ส่งการแจ้งเตือนเข้าช่อง Discord ของทีม"}
      connected={configured}
    >
      {editable ? (
        <form
          className="grid gap-3"
          onSubmit={(e) => {
            e.preventDefault();
            save.mutate(url.trim(), { onSuccess: () => setUrl("") });
          }}
        >
          <Field label="Webhook URL" htmlFor="discord-url" hint="Discord: ตั้งค่าช่อง → Integrations → Webhooks → Copy Webhook URL">
            <Input id="discord-url" type="password" autoComplete="off" placeholder={configured ? "ตั้งไว้แล้ว วางใหม่เพื่อเปลี่ยน" : "https://discord.com/api/webhooks/..."} value={url} onChange={(e) => setUrl(e.target.value)} />
          </Field>
          <div className="flex flex-wrap justify-end gap-2">
            {configured && source === "admin" ? (
              <Button type="button" variant="ghost" loading={remove.isPending} onClick={() => remove.mutate()}>
                ลบ webhook
              </Button>
            ) : null}
            <Button type="button" disabled={!configured} loading={test.isPending} onClick={() => test.mutate()}>
              ส่งข้อความทดสอบ
            </Button>
            <Button type="submit" variant="primary" disabled={!url.trim()} loading={save.isPending}>
              บันทึก
            </Button>
          </div>
        </form>
      ) : null}
    </ServiceCard>
  );
}
