"use client";

import { BrandIcon } from "@/components/brand-icon";
import { useQuery } from "@tanstack/react-query";
import { FolderPlus, Link2, MoreHorizontal, RefreshCw, Search } from "lucide-react";
import { Suspense, useState } from "react";
import { useConfirm } from "@/components/confirm";
import { Empty, Mono, PageHeader, QueryError, Stat, StatRow } from "@/components/page";
import { useUrlState } from "@/components/range";
import { Badge, StatusBadge, type Tone } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Checkbox, Dialog, DialogContent, Menu, MenuContent, MenuItem, MenuSeparator, MenuTrigger, Tabs, TabsList } from "@/components/ui/overlay";
import { Field, Input, Select } from "@/components/ui/field";
import { Panel, PanelHeader, Skeleton } from "@/components/ui/panel";
import { api } from "@/lib/api";
import { formatBytes, formatNumber, formatPercent, formatRelative } from "@/lib/format";
import { useAction } from "@/lib/mutate";
import { can } from "@/lib/perms";
import { keys } from "@/lib/realtime/handlers";
import { useMe } from "@/providers/app-providers";

type ZipMode = "off" | "index" | "extract-drive";
interface Root {
  id: string;
  name: string;
  primary: boolean;
  enabled: boolean;
  autoZip: boolean;
  initialized: boolean;
  lastScan: number;
  error: string | null;
  files: number;
  zipMode: ZipMode;
}
interface SourcesRes {
  configured: boolean;
  storage: { previewBytes: number; stagingBytes: number; previewLimitBytes: number; stagingLimitBytes: number; freeBytes: number };
  roots: Root[];
  jobs: { id: string; kind: string; state: string; attempts: number; error: string }[];
}
interface Progress {
  checkedAt: number;
  roots: { id: string; phase: string; known: boolean; total: number | null; discovered: number; completed: number; pending: number; errors: number; unknownArchives: number }[];
}

const PHASE: Record<string, { tone: Tone; label: string }> = {
  paused: { tone: "neutral", label: "หยุดชั่วคราว" },
  attention: { tone: "destructive", label: "ต้องตรวจ" },
  discovering: { tone: "primary", label: "กำลังค้นหาไฟล์" },
  "reading-archives": { tone: "primary", label: "กำลังอ่าน ZIP" },
  publishing: { tone: "primary", label: "กำลังเผยแพร่" },
  empty: { tone: "neutral", label: "ว่าง" },
  complete: { tone: "success", label: "ครบแล้ว" },
};
const ZIP: Record<ZipMode, string> = { off: "ไม่อ่าน ZIP", index: "อ่านเสียงใน ZIP", "extract-drive": "แตก ZIP ลง Drive" };

/* ---------- Roots ---------- */

function AddSource({ open, onOpenChange }: { open: boolean; onOpenChange: (v: boolean) => void }) {
  const [form, setForm] = useState({ folderUrl: "", name: "", primary: false, zipMode: "index" as "off" | "index", rightsAccepted: false });
  const add = useAction(() => api("v1/admin/sources", { method: "POST", body: { ...form, autoZip: form.zipMode === "index" } }), { success: "เพิ่มแหล่งแล้ว เริ่มสแกนอัตโนมัติ", invalidate: [keys.sources] });
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent title="เพิ่มโฟลเดอร์ Google Drive" description="Drive ที่เชื่อมไว้ต้องเข้าถึงโฟลเดอร์นี้ได้">
        <form
          className="grid gap-4"
          onSubmit={(e) => {
            e.preventDefault();
            add.mutate(undefined, { onSuccess: () => onOpenChange(false) });
          }}
        >
          <Field label="ลิงก์โฟลเดอร์" htmlFor="s-url">
            <Input id="s-url" placeholder="https://drive.google.com/drive/folders/…" value={form.folderUrl} onChange={(e) => setForm({ ...form, folderUrl: e.target.value })} />
          </Field>
          <Field label="ชื่อที่แสดง" htmlFor="s-name" hint="เว้นว่างเพื่อใช้ชื่อโฟลเดอร์ใน Drive">
            <Input id="s-name" value={form.name} onChange={(e) => setForm({ ...form, name: e.target.value })} />
          </Field>
          <Field label="ไฟล์ ZIP" htmlFor="s-zip">
            <Select id="s-zip" value={form.zipMode} onChange={(e) => setForm({ ...form, zipMode: e.target.value as "off" | "index" })}>
              <option value="index">อ่านเสียงใน ZIP</option>
              <option value="off">ไม่อ่าน ZIP</option>
            </Select>
          </Field>
          <Checkbox label="ตั้งเป็นแหล่งหลัก" checked={form.primary} onCheckedChange={(primary) => setForm({ ...form, primary })} />
          <Checkbox label="ยืนยันว่ามีสิทธิ์เผยแพร่เสียงในโฟลเดอร์นี้" checked={form.rightsAccepted} onCheckedChange={(rightsAccepted) => setForm({ ...form, rightsAccepted })} />
          <div className="flex justify-end gap-2">
            <Button onClick={() => onOpenChange(false)}>ยกเลิก</Button>
            <Button type="submit" variant="primary" disabled={!form.folderUrl.trim() || !form.rightsAccepted} loading={add.isPending}>
              เพิ่มแหล่ง
            </Button>
          </div>
        </form>
      </DialogContent>
    </Dialog>
  );
}

function RootsTab() {
  const me = useMe();
  const confirm = useConfirm();
  const [adding, setAdding] = useState(false);
  const q = useQuery({ queryKey: keys.sources, queryFn: () => api<SourcesRes>("v1/admin/sources"), refetchInterval: 15_000 });
  const progress = useQuery({ queryKey: [...keys.sources, "progress"], queryFn: () => api<Progress>("v1/admin/sources/progress"), refetchInterval: 15_000 });
  const act = useAction((v: { id: string; action: string; zipMode?: string }) => api(`v1/admin/sources/${v.id}`, { method: "PUT", body: v.zipMode ? { action: v.action, zipMode: v.zipMode } : { action: v.action } }), {
    success: "อัปเดตแหล่งแล้ว",
    invalidate: [keys.sources, keys.packs],
  });
  const manage = can(me, "sources.manage");
  const d = q.data;
  if (q.error) return <Panel><QueryError error={q.error} retry={() => void q.refetch()} /></Panel>;
  if (!d) return <Skeleton className="h-64" />;
  const byId = new Map(progress.data?.roots.map((r) => [r.id, r]));

  return (
    <div className="grid gap-6">
      <StatRow>
        <Stat label="แหล่งทั้งหมด" icon={<BrandIcon brand="googledrive" />} value={formatNumber(d.roots.length)} hint={d.configured ? "เชื่อม Google Drive แล้ว" : "ยังไม่ได้เชื่อม Google Drive"} tone={d.configured ? undefined : "warning"} />
        <Stat label="ไฟล์ที่พบ" value={formatNumber(d.roots.reduce((s, r) => s + r.files, 0))} />
        <Stat label="Preview cache" value={formatBytes(d.storage.previewBytes)} hint={`จำกัด ${formatBytes(d.storage.previewLimitBytes)}`} />
        <Stat label="พื้นที่ว่างบนเซิร์ฟเวอร์" value={formatBytes(d.storage.freeBytes)} />
      </StatRow>
      <Panel>
        <PanelHeader
          title={
            <span className="flex items-center gap-2">
              <BrandIcon brand="googledrive" />
              โฟลเดอร์ใน Google Drive
            </span>
          }
          description="worker สแกนโฟลเดอร์เหล่านี้และเผยแพร่เสียงเป็นแพ็กอัตโนมัติ"
          actions={
            manage ? (
              <Button size="sm" variant="primary" onClick={() => setAdding(true)} disabled={!d.configured}>
                <FolderPlus /> เพิ่มโฟลเดอร์
              </Button>
            ) : null
          }
        />
        {d.roots.length === 0 ? (
          <Empty title="ยังไม่มีแหล่ง">เชื่อม Google Drive แล้วเพิ่มโฟลเดอร์แรก</Empty>
        ) : (
          <ul className="divide-y divide-border">
            {d.roots.map((r) => {
              const p = byId.get(r.id);
              const phase = PHASE[p?.phase ?? (r.enabled ? "discovering" : "paused")]!;
              const ratio = p?.total ? p.completed / p.total : null;
              const run = (action: string, title: string, description: string, extra: { zipMode?: string; destructive?: boolean } = {}) =>
                confirm.ask({ title: `${title}: ${r.name}`, description, confirmLabel: title, destructive: extra.destructive, typeToConfirm: action === "remove" ? "REMOVE" : undefined }, () => act.mutateAsync({ id: r.id, action, zipMode: extra.zipMode }).then(() => undefined));
              return (
                <li key={r.id} className="grid gap-2 px-4 py-3.5 text-[13px]">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="font-medium">{r.name}</span>
                    {r.primary ? <Badge tone="primary">หลัก</Badge> : null}
                    <StatusBadge {...phase} />
                    <Badge>{ZIP[r.zipMode]}</Badge>
                    <span className="ml-auto text-muted">สแกนล่าสุด {r.lastScan ? formatRelative(r.lastScan) : "–"}</span>
                    {manage ? (
                      <Menu>
                        <MenuTrigger asChild>
                          <Button size="icon-sm" variant="ghost" aria-label={`การทำงานของ ${r.name}`}>
                            <MoreHorizontal />
                          </Button>
                        </MenuTrigger>
                        <MenuContent>
                          <MenuItem onSelect={() => act.mutate({ id: r.id, action: "rescan" })}>สแกนใหม่</MenuItem>
                          {r.enabled ? <MenuItem onSelect={() => act.mutate({ id: r.id, action: "pause" })}>หยุดชั่วคราว</MenuItem> : <MenuItem onSelect={() => act.mutate({ id: r.id, action: "resume" })}>ทำต่อ</MenuItem>}
                          {!r.primary ? <MenuItem onSelect={() => act.mutate({ id: r.id, action: "primary" })}>ตั้งเป็นแหล่งหลัก</MenuItem> : null}
                          {r.zipMode !== "index" ? (
                            <MenuItem onSelect={() => run("zip-mode", "อ่านเสียงใน ZIP", "worker จะเปิดไฟล์ ZIP ในโฟลเดอร์นี้และนำเสียงเข้าแพ็ก", { zipMode: "index" })}>อ่านเสียงใน ZIP</MenuItem>
                          ) : (
                            <MenuItem onSelect={() => run("zip-mode", "หยุดอ่าน ZIP", "เสียงที่มาจาก ZIP แล้วยังอยู่ ไฟล์ ZIP ใหม่จะไม่ถูกอ่าน", { zipMode: "off" })}>หยุดอ่าน ZIP</MenuItem>
                          )}
                          <MenuSeparator />
                          <MenuItem destructive onSelect={() => run("remove", "นำแหล่งออก", "แพ็กจากโฟลเดอร์นี้จะหายจากคลัง ไฟล์ใน Google Drive ไม่ถูกลบ", { destructive: true })}>
                            นำแหล่งออก
                          </MenuItem>
                        </MenuContent>
                      </Menu>
                    ) : null}
                  </div>
                  {p ? (
                    <div className="grid gap-1">
                      <div className="h-1.5 overflow-hidden rounded-full bg-surface-2" role="progressbar" aria-label={`ความคืบหน้า ${r.name}`} aria-valuemin={0} aria-valuemax={100} aria-valuenow={ratio === null ? undefined : Math.round(ratio * 100)}>
                        <div className="h-full rounded-full bg-primary" style={{ width: `${ratio === null ? 0 : ratio * 100}%` }} />
                      </div>
                      <p className="num text-muted">
                        {p.known && p.total !== null ? `${formatNumber(p.completed)} / ${formatNumber(p.total)} ไฟล์ (${formatPercent(ratio)})` : `พบแล้ว ${formatNumber(p.discovered)} ไฟล์ ยังนับไม่ครบ`}
                        {p.pending ? ` · รอ ${formatNumber(p.pending)}` : ""}
                        {p.errors ? ` · ผิดพลาด ${formatNumber(p.errors)}` : ""}
                      </p>
                    </div>
                  ) : null}
                  {r.error ? <p className="text-destructive">{r.error}</p> : null}
                </li>
              );
            })}
          </ul>
        )}
      </Panel>
      {d.jobs.length ? (
        <Panel>
          <PanelHeader title="งานของแหล่งที่ยังไม่เสร็จ" description="ดูทั้งหมดและสั่ง retry ได้ในหน้า Jobs" />
          <ul className="divide-y divide-border">
            {d.jobs.slice(0, 30).map((j) => (
              <li key={j.id} className="flex items-center gap-3 px-4 py-2.5 text-[13px]">
                <Badge tone={j.state === "failed" ? "destructive" : "neutral"}>{j.state}</Badge>
                <Mono>{j.kind}</Mono>
                <span className="min-w-0 flex-1 truncate text-muted">{j.error || "–"}</span>
                <span className="num text-subtle">ลอง {j.attempts}</span>
              </li>
            ))}
          </ul>
        </Panel>
      ) : null}
      <AddSource open={adding} onOpenChange={setAdding} />
      {confirm.dialog}
    </div>
  );
}

/* ---------- Archives ---------- */

interface ArchiveList {
  archives: { id: string; name: string; path: string; size: number; state: string; attempts: number; error: string; reason: string; imported: number }[];
  summary: { total: number; ready: number; problems: number; sounds: number };
}

function ArchivesTab() {
  const me = useMe();
  const sources = useQuery({ queryKey: keys.sources, queryFn: () => api<SourcesRes>("v1/admin/sources") });
  const [root, setRoot] = useState("");
  const [problemsOnly, setProblemsOnly] = useState(true);
  const rootId = root || sources.data?.roots[0]?.id || "";
  const q = useQuery({ queryKey: [...keys.sources, "archives", rootId], queryFn: () => api<ArchiveList>(`v1/admin/sources/${rootId}/archives`), enabled: !!rootId });
  const retry = useAction((file: string) => api<{ jobs: number }>(`v1/admin/sources/${rootId}/archives/${file}/retry`, { method: "POST" }), { success: (r) => `ส่งเข้าคิว ${r.jobs} งาน`, invalidate: [keys.sources] });
  const rows = (q.data?.archives ?? []).filter((a) => !problemsOnly || a.error || a.state === "failed");

  return (
    <div className="grid gap-6">
      <StatRow>
        <Stat label="ไฟล์ ZIP" value={formatNumber(q.data?.summary.total)} loading={q.isPending && !!rootId} />
        <Stat label="อ่านแล้ว" value={formatNumber(q.data?.summary.ready)} loading={q.isPending && !!rootId} />
        <Stat label="มีปัญหา" value={formatNumber(q.data?.summary.problems)} tone={q.data?.summary.problems ? "warning" : undefined} loading={q.isPending && !!rootId} />
        <Stat label="เสียงจาก ZIP" value={formatNumber(q.data?.summary.sounds)} loading={q.isPending && !!rootId} />
      </StatRow>
      <Panel>
        <PanelHeader
          title="ไฟล์ ZIP ในแหล่ง"
          description="ตรวจไฟล์ที่อ่านไม่ได้ (เข้ารหัส เสีย หรือมีเส้นทางไม่ปลอดภัย) worker ไม่แตกไฟล์ที่อาจเป็น zip bomb หรือ path traversal"
          actions={
            <>
              <Checkbox label="เฉพาะที่มีปัญหา" checked={problemsOnly} onCheckedChange={setProblemsOnly} />
              <Select aria-label="แหล่ง" value={rootId} onChange={(e) => setRoot(e.target.value)} className="h-8 w-56">
                {sources.data?.roots.map((r) => (
                  <option key={r.id} value={r.id}>
                    {r.name}
                  </option>
                ))}
              </Select>
            </>
          }
        />
        {q.error ? (
          <QueryError error={q.error} retry={() => void q.refetch()} />
        ) : !rootId ? (
          <Empty title="ยังไม่มีแหล่ง" />
        ) : !q.data ? (
          <Skeleton className="m-4 h-32" />
        ) : rows.length === 0 ? (
          <Empty title={problemsOnly ? "ไม่มีไฟล์ ZIP ที่มีปัญหา" : "ไม่มีไฟล์ ZIP"} />
        ) : (
          <ul className="divide-y divide-border">
            {rows.slice(0, 500).map((a) => (
              <li key={a.id} className="flex flex-wrap items-start gap-3 px-4 py-3 text-[13px]">
                <div className="min-w-0 flex-1">
                  <p className="truncate font-medium" title={a.path}>
                    {a.name}
                  </p>
                  <p className="text-muted">
                    {formatBytes(a.size)} · {a.imported ? `นำเข้า ${formatNumber(a.imported)} เสียง` : "ยังไม่ได้นำเข้า"}
                    {a.reason ? ` · ${a.reason}` : ""}
                  </p>
                  {a.error ? <p className="text-destructive">{a.error}</p> : null}
                </div>
                <Badge tone={a.state === "failed" ? "destructive" : a.state === "complete" ? "success" : "neutral"}>{a.state}</Badge>
                {can(me, "sources.manage") && (a.error || a.state === "failed") ? (
                  <Button size="sm" variant="ghost" onClick={() => retry.mutate(a.id)}>
                    <RefreshCw /> ลองใหม่
                  </Button>
                ) : null}
              </li>
            ))}
          </ul>
        )}
      </Panel>
    </div>
  );
}

/* ---------- Drive connection ---------- */

interface DriveConnection {
  configured: boolean;
  clientId: string;
  clientSource: string;
  redirectUri: string;
  connected: boolean;
  reauthorizationRequired: boolean;
  source: string;
  scopes: string[];
}

function DriveTab() {
  const me = useMe();
  const confirm = useConfirm();
  const q = useQuery({ queryKey: [...keys.sources, "drive"], queryFn: () => api<DriveConnection>("v1/admin/drive/connection") });
  const connect = useAction(() => api<{ url: string }>("v1/admin/drive/oauth/start", { method: "POST" }), { success: "เปิดหน้ายืนยันของ Google ในแท็บใหม่แล้ว" });
  const disconnect = useAction(() => api("v1/admin/drive/disconnect", { method: "POST" }), { success: "ตัดการเชื่อม Drive แล้ว", invalidate: [keys.sources] });
  const d = q.data;
  const write = can(me, "settings.write");
  if (q.error) return <Panel><QueryError error={q.error} retry={() => void q.refetch()} /></Panel>;
  if (!d) return <Skeleton className="h-48" />;
  return (
    <Panel>
      <PanelHeader
        title={
          <span className="flex items-center gap-2">
            <BrandIcon brand="googledrive" />
            การเชื่อม Google Drive
          </span>
        }
        actions={d.connected ? (d.reauthorizationRequired ? <StatusBadge tone="warning" label="ต้องยืนยันสิทธิ์ใหม่" /> : <StatusBadge tone="success" label="เชื่อมแล้ว" />) : <StatusBadge tone="neutral" label="ยังไม่เชื่อม" />}
      />
      <dl className="grid gap-3 p-4 text-[13px] sm:grid-cols-2">
        <div>
          <dt className="text-muted">OAuth client</dt>
          <dd>{d.configured ? <Mono>{d.clientId}</Mono> : "ยังไม่ได้ตั้ง"} <span className="text-muted">({d.clientSource})</span></dd>
        </div>
        <div>
          <dt className="text-muted">ที่มาของสิทธิ์</dt>
          <dd>{d.source}</dd>
        </div>
        <div className="sm:col-span-2">
          <dt className="text-muted">Scopes</dt>
          <dd className="flex flex-wrap gap-1.5">{d.scopes.length ? d.scopes.map((s) => <Mono key={s}>{s.replace("https://www.googleapis.com/auth/", "")}</Mono>) : "–"}</dd>
        </div>
      </dl>
      {write ? (
        <div className="flex flex-wrap gap-2 border-t border-border p-4">
          <Button
            variant="primary"
            disabled={!d.configured}
            loading={connect.isPending}
            onClick={() =>
              connect.mutate(undefined, {
                onSuccess: (r) => {
                  window.open(r.url, "_blank", "noopener,noreferrer");
                },
              })
            }
          >
            <Link2 /> {d.connected ? "ยืนยันสิทธิ์ใหม่" : "เชื่อม Google Drive"}
          </Button>
          {d.connected ? (
            <Button variant="ghost" onClick={() => confirm.ask({ title: "ตัดการเชื่อม Google Drive", description: "worker จะหยุดสแกนและนำเข้าจนกว่าจะเชื่อมใหม่ เสียงที่เผยแพร่แล้วยังฟังได้ถ้ามี preview", confirmLabel: "ตัดการเชื่อม", destructive: true }, () => disconnect.mutateAsync(undefined).then(() => undefined))}>
              ตัดการเชื่อม
            </Button>
          ) : null}
          <p className="w-full text-[13px] text-muted">OAuth client secret ตั้งได้จาก desktop หรือ env บนเซิร์ฟเวอร์เท่านั้น เว็บนี้ไม่รับความลับ</p>
        </div>
      ) : null}
    </Panel>
  );
}

/* ---------- SampleDrive ---------- */

interface SampleDriveRes {
  packs: { id: number; title: string; url: string; size: string; direct: string }[];
  total: number;
  jobs: { id: string; postId: number; title: string; state: string; phase: string; error: string; downloadedBytes: number; totalBytes: number; completedFiles: number; totalFiles: number }[];
  roots: { id: string; name: string }[];
  connected: boolean;
}

function SampleDriveTab() {
  const me = useMe();
  const [text, setText] = useState("");
  const [search, setSearch] = useState("");
  const [offset, setOffset] = useState(0);
  const [root, setRoot] = useState("");
  const qs = new URLSearchParams({ offset: String(offset) });
  if (search) qs.set("text", search);
  const q = useQuery({ queryKey: [...keys.sources, "sampledrive", qs.toString()], queryFn: () => api<SampleDriveRes>(`v1/admin/sampledrive?${qs}`), refetchInterval: 15_000, placeholderData: (p) => p });
  const sync = useAction(() => api<{ count: number }>("v1/admin/sampledrive/sync", { method: "POST", body: { page: 1 } }), { success: (r) => `อัปเดตรายการ ${r.count} แพ็ก`, invalidate: [keys.sources] });
  const importPack = useAction((postId: number) => api("v1/admin/sampledrive/import", { method: "POST", body: { postId, rootId: root || q.data?.roots[0]?.id } }), { success: "ส่งเข้าคิวนำเข้าแล้ว", invalidate: [keys.sources] });
  const job = useAction((v: { id: string; action: "retry" | "cancel" }) => api(`v1/admin/sampledrive/jobs/${v.id}/${v.action}`, { method: "POST", body: {} }), { success: "อัปเดตงานแล้ว", invalidate: [keys.sources] });
  const manage = can(me, "sources.manage");
  const d = q.data;
  if (q.error) return <Panel><QueryError error={q.error} retry={() => void q.refetch()} /></Panel>;

  return (
    <div className="grid gap-6">
      {d?.jobs.length ? (
        <Panel>
          <PanelHeader title="งานนำเข้า" />
          <ul className="divide-y divide-border">
            {d.jobs.map((j) => (
              <li key={j.id} className="flex flex-wrap items-center gap-3 px-4 py-2.5 text-[13px]">
                <span className="min-w-0 flex-1 truncate">{j.title}</span>
                <span className="num text-muted">{j.totalBytes ? `${formatBytes(j.downloadedBytes)} / ${formatBytes(j.totalBytes)}` : j.phase}</span>
                <Badge tone={j.state === "failed" ? "destructive" : j.state === "complete" ? "success" : "neutral"}>{j.state}</Badge>
                {j.error ? <span className="w-full text-destructive">{j.error}</span> : null}
                {manage && (j.state === "failed" || j.state === "cancelled") ? (
                  <Button size="sm" variant="ghost" onClick={() => job.mutate({ id: j.id, action: "retry" })}>
                    ลองใหม่
                  </Button>
                ) : null}
                {manage && (j.state === "queued" || j.state === "running") ? (
                  <Button size="sm" variant="ghost" onClick={() => job.mutate({ id: j.id, action: "cancel" })}>
                    ยกเลิก
                  </Button>
                ) : null}
              </li>
            ))}
          </ul>
        </Panel>
      ) : null}
      <Panel>
        <PanelHeader
          title="แพ็กจาก SampleDrive"
          description={d ? `${formatNumber(d.total)} แพ็กในรายการ นำเข้าไปยังโฟลเดอร์ Drive ที่เลือก` : undefined}
          actions={
            manage ? (
              <>
                <Select aria-label="นำเข้าไปที่" value={root} onChange={(e) => setRoot(e.target.value)} className="h-8 w-48">
                  {d?.roots.map((r) => (
                    <option key={r.id} value={r.id}>
                      {r.name}
                    </option>
                  ))}
                </Select>
                <Button size="sm" onClick={() => sync.mutate(undefined)} loading={sync.isPending}>
                  <RefreshCw /> อัปเดตรายการ
                </Button>
              </>
            ) : null
          }
        />
        <form
          className="flex gap-2 border-b border-border p-3"
          onSubmit={(e) => {
            e.preventDefault();
            setOffset(0);
            setSearch(text.trim());
          }}
        >
          <div className="relative flex-1">
            <Search className="pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2 text-subtle" />
            <Input aria-label="ค้นหาแพ็ก" placeholder="ชื่อแพ็ก แล้วกด Enter" value={text} onChange={(e) => setText(e.target.value)} className="pl-8" />
          </div>
        </form>
        {!d ? (
          <Skeleton className="m-4 h-32" />
        ) : d.packs.length === 0 ? (
          <Empty title="ไม่พบแพ็ก" />
        ) : (
          <ul className="divide-y divide-border">
            {d.packs.map((p) => (
              <li key={p.id} className="flex items-center gap-3 px-4 py-2.5 text-[13px]">
                <a href={p.url} target="_blank" rel="noreferrer" className="min-w-0 flex-1 truncate hover:underline">
                  {p.title}
                </a>
                <span className="num text-muted">{p.size || "–"}</span>
                {manage ? (
                  <Button size="sm" variant="ghost" disabled={!d.connected || !d.roots.length} onClick={() => importPack.mutate(p.id)}>
                    นำเข้า
                  </Button>
                ) : null}
              </li>
            ))}
          </ul>
        )}
        <div className="flex items-center justify-between border-t border-border px-4 py-2.5 text-[13px] text-muted">
          <span className="num">{d?.total ? `${formatNumber(offset + 1)}–${formatNumber(Math.min(offset + 50, d.total))} จาก ${formatNumber(d.total)}` : ""}</span>
          <span className="flex gap-2">
            <Button size="sm" disabled={offset === 0} onClick={() => setOffset(Math.max(0, offset - 50))}>
              ก่อนหน้า
            </Button>
            <Button size="sm" disabled={!d || offset + 50 >= d.total} onClick={() => setOffset(offset + 50)}>
              ถัดไป
            </Button>
          </span>
        </div>
      </Panel>
    </div>
  );
}

function SourcesPage() {
  const url = useUrlState();
  const tabs = [
    { value: "roots", label: "แหล่งใน Drive" },
    { value: "archives", label: "ไฟล์ ZIP" },
    { value: "drive", label: "การเชื่อม Drive" },
    { value: "sampledrive", label: "SampleDrive" },
  ];
  const tab = tabs.some((t) => t.value === url.get("tab")) ? url.get("tab") : "roots";
  return (
    <>
      <PageHeader title="Sources & Imports" description="แหล่งไฟล์เสียงใน Google Drive ความคืบหน้าการนำเข้า และการตรวจไฟล์ ZIP" />
      <Tabs value={tab} onValueChange={(v) => url.set({ tab: v === "roots" ? null : v })}>
        <div className="mb-6 border-b border-border">
          <TabsList items={tabs} />
        </div>
      </Tabs>
      {tab === "archives" ? <ArchivesTab /> : tab === "drive" ? <DriveTab /> : tab === "sampledrive" ? <SampleDriveTab /> : <RootsTab />}
    </>
  );
}

export default function Page() {
  return (
    <Suspense>
      <SourcesPage />
    </Suspense>
  );
}
