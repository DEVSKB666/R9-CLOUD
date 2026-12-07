"use client";

import { useQuery } from "@tanstack/react-query";
import { MoreHorizontal, Plus, RefreshCw, Search } from "lucide-react";
import { Suspense, useState } from "react";
import { useConfirm } from "@/components/confirm";
import { DataTable, type Column } from "@/components/data-table";
import { Empty, PageHeader, QueryError, Stat, StatRow } from "@/components/page";
import { useUrlState } from "@/components/range";
import { Badge, StatusBadge, type Tone } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Field, Input, Select, Textarea } from "@/components/ui/field";
import { Dialog, DialogContent, Drawer, Menu, MenuContent, MenuItem, MenuSeparator, MenuTrigger, Switch, Tabs, TabsList } from "@/components/ui/overlay";
import { Panel, PanelHeader, Skeleton } from "@/components/ui/panel";
import { api } from "@/lib/api";
import { formatNumber } from "@/lib/format";
import { useAction } from "@/lib/mutate";
import { can } from "@/lib/perms";
import { keys } from "@/lib/realtime/handlers";
import { useMe } from "@/providers/app-providers";
import type { SettingsResponse } from "@/features/types";
import { CoverEditor } from "@/features/covers/cover-editor";
import { coverThumbnail } from "@/features/covers/cover-library";
import { GenresTab, splitGenres } from "@/features/genres/genres-tab";
import { GenrePicker } from "@/features/genres/genre-picker";

interface Pack {
  id: string;
  title: string;
  description: string;
  genre: string;
  tags: string[];
  coverAssetId: string | null;
  state: string;
  sounds: number;
  presets: number;
  sources: { rootId: string; fileId: string }[];
}

const STATE: Record<string, { tone: Tone; label: string }> = {
  published: { tone: "success", label: "เผยแพร่" },
  draft: { tone: "neutral", label: "ซ่อน" },
  deleted: { tone: "destructive", label: "ลบแล้ว" },
};

function Cover({ id, title, size = 40 }: { id: string | null; title: string; size?: number }) {
  return id ? (
    // eslint-disable-next-line @next/next/no-img-element -- authenticated proxy image, not optimisable by next/image
    <img src={coverThumbnail(id)} alt="" width={size} height={size} loading="lazy" className="shrink-0 rounded-[6px] border border-border object-cover" style={{ width: size, height: size }} />
  ) : (
    <span aria-hidden className="grid shrink-0 place-items-center rounded-[6px] border border-border bg-surface-2 text-[11px] text-subtle" style={{ width: size, height: size }}>
      {title.slice(0, 2).toUpperCase()}
    </span>
  );
}

/* ---------- Pack edit drawer: metadata + web cover ---------- */

function PackDrawer({ pack, onClose }: { pack: Pack | null; onClose: () => void }) {
  const me = useMe();
  const write = can(me, "catalog.write");
  const [shown, setShown] = useState<string | null>(null);
  const [draft, setDraft] = useState({ name: "", description: "", tags: "" });
  if (pack && shown !== pack.id) {
    setShown(pack.id);
    setDraft({ name: pack.title, description: pack.description ?? "", tags: pack.tags.join(", ") });
  }
  const save = useAction((patch: Record<string, unknown>) => api(`v1/admin/packs/${pack?.id}/metadata`, { method: "PATCH", body: { patch } }), { success: "บันทึกแพ็กแล้ว", invalidate: [keys.packs, keys.library] });
  const resetName = useAction(() => api(`v1/admin/packs/${pack?.id}/metadata`, { method: "PATCH", body: { resetFields: ["name"] } }), { success: "ใช้ชื่อจาก Drive แล้ว", invalidate: [keys.packs] });
  const clear = useAction(() => api(`v1/admin/packs/${pack?.id}/cover`, { method: "PUT", body: { coverAssetId: null } }), { success: "ล้างปกที่เลือกเองแล้ว", invalidate: [keys.packs] });
  if (!pack) return null;

  const tags = draft.tags.split(",").map((t) => t.trim()).filter(Boolean);
  const patch: Record<string, unknown> = {};
  if (draft.name.trim() && draft.name.trim() !== pack.title) patch.name = draft.name.trim();
  if (draft.description !== (pack.description ?? "")) patch.description = draft.description;
  if (tags.join("\n") !== pack.tags.join("\n")) patch.tags = tags;

  return (
    <Drawer open onOpenChange={(v) => !v && onClose()} title={pack.title} description={`${formatNumber(pack.sounds)} เสียง · ${formatNumber(pack.presets)} preset`}>
      <div className="grid gap-6">
        <form
          className="grid gap-4"
          onSubmit={(e) => {
            e.preventDefault();
            if (Object.keys(patch).length) save.mutate(patch);
          }}
        >
          <fieldset disabled={!write} className="grid gap-4">
            <Field label="ชื่อแพ็ก" htmlFor="p-name">
              <Input id="p-name" value={draft.name} onChange={(e) => setDraft({ ...draft, name: e.target.value })} />
            </Field>
            <Field label="รายละเอียด" htmlFor="p-description">
              <Textarea id="p-description" maxLength={1500} value={draft.description} onChange={(e) => setDraft({ ...draft, description: e.target.value })} />
            </Field>
            <Field label="แท็ก (คั่นด้วย ,)" htmlFor="p-tags">
              <Input id="p-tags" value={draft.tags} onChange={(e) => setDraft({ ...draft, tags: e.target.value })} />
            </Field>
          </fieldset>
          {write ? (
            <div className="flex justify-between gap-2">
              {pack.sources.length > 0 && <Button variant="ghost" onClick={() => resetName.mutate(undefined)}>
                ใช้ชื่อจาก Drive
              </Button>}
              <Button type="submit" variant="primary" disabled={!Object.keys(patch).length} loading={save.isPending}>
                บันทึก
              </Button>
            </div>
          ) : null}
        </form>

        <section className="grid gap-3">
          <h3 className="text-[13px] font-semibold">แนวเพลงของแพ็ก</h3>
          {write ? <GenrePicker key={pack.id} packId={pack.id} current={splitGenres(pack.genre)} /> : <p className="text-[13px] text-muted">{pack.genre || "–"}</p>}
        </section>

        <section className="grid gap-3">
          <h3 className="text-[13px] font-semibold">ปก</h3>
          <div className="flex items-center gap-3">
            <Cover id={pack.coverAssetId} title={pack.title} size={96} />
            {write && pack.coverAssetId ? (
              <Button size="sm" variant="ghost" onClick={() => clear.mutate(undefined)}>
                กลับไปใช้ปกอัตโนมัติ
              </Button>
            ) : null}
          </div>
          {write ? <CoverEditor key={pack.id} packId={pack.id} title={pack.title} currentCover={pack.coverAssetId} /> : null}
        </section>
      </div>
    </Drawer>
  );
}

/* ---------- Packs tab ---------- */

function CreatePack({ onClose, onCreated }: { onClose: () => void; onCreated: (id: string) => void }) {
  const [title, setTitle] = useState("");
  const [description, setDescription] = useState("");
  const create = useAction(() => api<{ id: string }>("v1/admin/packs", {
    method: "POST",
    body: { title: title.trim(), description: description.trim(), priceMinor: 0, importByName: true, reason: "Created draft from Admin Web" },
  }), { success: "สร้างฉบับร่างแล้ว", invalidate: [keys.packs] });
  return (
    <Dialog open onOpenChange={(open) => { if (!open) onClose(); }}>
      <DialogContent title="สร้าง Sample Pack" description="ใช้ชื่อเดียวกับโฟลเดอร์แพ็กใน Google Drive เพื่อให้ไฟล์ที่นำเข้ามาอยู่ในฉบับร่างนี้">
        <form className="grid gap-4" onSubmit={(e) => {
          e.preventDefault();
          if (title.trim()) create.mutate(undefined, { onSuccess: (result) => onCreated(result.id) });
        }}>
          <Field label="ชื่อแพ็ก" htmlFor="draft-pack-title">
            <Input id="draft-pack-title" required maxLength={120} value={title} onChange={(e) => setTitle(e.target.value)} />
          </Field>
          <Field label="รายละเอียด" htmlFor="draft-pack-description">
            <Textarea id="draft-pack-description" maxLength={1500} value={description} onChange={(e) => setDescription(e.target.value)} />
          </Field>
          <div className="flex justify-end gap-2">
            <Button onClick={onClose}>ยกเลิก</Button>
            <Button type="submit" variant="primary" disabled={!title.trim()} loading={create.isPending}>สร้างฉบับร่าง</Button>
          </div>
        </form>
      </DialogContent>
    </Dialog>
  );
}

function PacksTab() {
  const me = useMe();
  const confirm = useConfirm();
  const url = useUrlState();
  const text = url.get("q").toLowerCase();
  const state = url.get("state");
  const [open, setOpen] = useState<string | null>(null);
  const [creating, setCreating] = useState(false);
  const q = useQuery({ queryKey: [...keys.packs, "management"], queryFn: () => api<{ packs: Pack[] }>("v1/admin/pack-management") });
  const act = useAction((v: { id: string; action: string }) => api(`v1/admin/pack-management/${v.id}`, { method: "POST", body: { action: v.action } }), { success: "อัปเดตแพ็กแล้ว", invalidate: [keys.packs, keys.library] });
  const write = can(me, "catalog.write");
  const settings = useQuery({ queryKey: keys.settings, queryFn: () => api<SettingsResponse>("v1/admin/settings") });
  const featured = settings.data?.settings["packs.featured"].ids ?? [];
  const feature = useAction(
    (ids: string[]) => api("v1/admin/settings/packs.featured", { method: "PUT", body: { value: { ids }, reason: "Featured packs changed in Admin Web" } }),
    { success: "อัปเดตแพ็กแนะนำแล้ว", invalidate: [keys.settings, keys.packs] },
  );
  const rows = (q.data?.packs ?? []).filter((p) => (!state || p.state === state) && (!text || p.title.toLowerCase().includes(text) || p.genre.toLowerCase().includes(text)));
  const counts = (s: string) => q.data?.packs.filter((p) => p.state === s).length;

  const columns: Column<Pack>[] = [
    {
      id: "title",
      header: "แพ็ก",
      cell: ({ row }) => (
        <span className="flex min-w-0 items-center gap-3">
          <Cover id={row.original.coverAssetId} title={row.original.title} size={32} />
          <span className="truncate">{row.original.title}</span>
          {featured.includes(row.original.id) ? <Badge tone="primary">แนะนำ</Badge> : null}
        </span>
      ),
    },
    { id: "genre", header: "แนว", size: 140, cell: ({ row }) => <span className="block truncate text-muted">{row.original.genre || "–"}</span> },
    { id: "sounds", header: "เสียง", size: 90, cell: ({ row }) => <span className="num">{formatNumber(row.original.sounds)}</span> },
    { id: "presets", header: "Preset", size: 90, cell: ({ row }) => <span className="num">{formatNumber(row.original.presets)}</span> },
    { id: "state", header: "สถานะ", size: 120, cell: ({ row }) => <StatusBadge {...(STATE[row.original.state] ?? { tone: "neutral", label: row.original.state })} /> },
    {
      id: "actions",
      size: 56,
      header: () => <span className="sr-only">การทำงาน</span>,
      cell: ({ row }) => {
        const p = row.original;
        if (!write) return null;
        const run = (action: string, title: string, description: string, destructive = false) =>
          confirm.ask({ title: `${title}: ${p.title}`, description, confirmLabel: title, destructive, typeToConfirm: action === "delete" ? "DELETE" : undefined }, () => act.mutateAsync({ id: p.id, action }).then(() => undefined));
        return (
          <span onClick={(e) => e.stopPropagation()}>
            <Menu>
              <MenuTrigger asChild>
                <Button size="icon" variant="ghost" aria-label={`การทำงานของ ${p.title}`}>
                  <MoreHorizontal />
                </Button>
              </MenuTrigger>
              <MenuContent>
                {p.state === "published" ? (
                  <MenuItem onSelect={() => run("hide", "ซ่อนแพ็ก", "ผู้ใช้จะไม่เห็นแพ็กนี้ในแอป ข้อมูลยังอยู่ครบ")}>ซ่อน</MenuItem>
                ) : p.state === "deleted" ? (
                  <MenuItem onSelect={() => run("restore", "กู้คืนแพ็ก", "แพ็กจะกลับมาเผยแพร่และสแกนไฟล์ใหม่")}>กู้คืน</MenuItem>
                ) : p.sounds + p.presets > 0 ? (
                  <MenuItem onSelect={() => run("publish", "เผยแพร่แพ็ก", "ผู้ใช้จะเห็นแพ็กนี้ในแอปทันที")}>เผยแพร่</MenuItem>
                ) : <MenuItem disabled>เพิ่มเสียงหรือ preset ก่อนเผยแพร่</MenuItem>}
                {featured.includes(p.id) ? (
                  <MenuItem onSelect={() => feature.mutate(featured.filter((id) => id !== p.id))}>เลิกแนะนำในแอป</MenuItem>
                ) : p.state === "published" ? (
                  <MenuItem disabled={featured.length >= 24} onSelect={() => feature.mutate([...featured, p.id])}>
                    {featured.length >= 24 ? "แนะนำได้สูงสุด 24 แพ็ก" : "แนะนำในแอป (ขึ้นก่อน)"}
                  </MenuItem>
                ) : null}
                {can(me, "sources.manage") ? <MenuItem onSelect={() => run("rescan", "สแกนแพ็กใหม่", "อ่านไฟล์ของแพ็กนี้จาก Drive อีกครั้ง")}>สแกนใหม่</MenuItem> : null}
                <MenuSeparator />
                <MenuItem destructive onSelect={() => run("delete", "ลบแพ็ก", "ลบแพ็กและเสียงทั้งหมดออกจากฐานข้อมูล ไฟล์ใน Google Drive ไม่ถูกแตะ ถ้าต้องการกลับมาต้องสแกน Drive ใหม่", true)}>
                  ลบออกจากคลัง
                </MenuItem>
              </MenuContent>
            </Menu>
          </span>
        );
      },
    },
  ];

  return (
    <div className="grid gap-6">
      <StatRow>
        <Stat label="แพ็กทั้งหมด" value={formatNumber(q.data?.packs.length)} loading={q.isPending} />
        <Stat label="เผยแพร่" value={formatNumber(counts("published"))} loading={q.isPending} />
        <Stat label="ซ่อน" value={formatNumber(counts("draft"))} loading={q.isPending} />
        <Stat label="ไม่มีปก" value={formatNumber(q.data?.packs.filter((p) => !p.coverAssetId).length)} loading={q.isPending} />
      </StatRow>
      <Panel>
        <div className="flex flex-wrap items-center gap-2 border-b border-border p-3">
          <div className="relative min-w-56 flex-1">
            <Search className="pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2 text-subtle" />
            <Input aria-label="ค้นหาแพ็ก" placeholder="ชื่อหรือแนวเพลง" defaultValue={url.get("q")} onChange={(e) => url.set({ q: e.target.value })} className="pl-8" />
          </div>
          <Select aria-label="สถานะ" value={state} onChange={(e) => url.set({ state: e.target.value })} className="w-40">
            <option value="">ทุกสถานะ</option>
            <option value="published">เผยแพร่</option>
            <option value="draft">ซ่อน</option>
            <option value="deleted">ลบแล้ว</option>
          </Select>
          {write && <Button variant="primary" onClick={() => setCreating(true)}><Plus /> สร้างแพ็ก</Button>}
        </div>
        {q.error ? (
          <QueryError error={q.error} retry={() => void q.refetch()} />
        ) : (
          <DataTable label="แพ็ก" columns={columns} data={rows} getRowId={(r) => r.id} loading={q.isPending} onRowClick={(pack) => setOpen(pack.id)} empty={<Empty title="ไม่พบแพ็ก" />} />
        )}
      </Panel>
      {creating && <CreatePack onClose={() => setCreating(false)} onCreated={(id) => {
        setCreating(false);
        setOpen(id);
      }} />}
      <PackDrawer pack={q.data?.packs.find((p) => p.id === open) ?? null} onClose={() => setOpen(null)} />
      {confirm.dialog}
    </div>
  );
}

/* ---------- Covers tab ---------- */

interface CoverStatus {
  provider: string;
  configured: boolean;
  dailyLimit: number;
  states: Record<string, number>;
  packs: { id: string; title: string; state: string; error: string; coverAssetId: string; source: string }[];
}
const COVER_STATE: Record<string, string> = { missing: "ไม่มีปก", local: "รอค้นหา", searching: "กำลังค้นหา", review: "รอตรวจ", failed: "ล้มเหลว", verified: "ยืนยันแล้ว", archive: "จากไฟล์ ZIP", drive: "จาก Drive" };

function CoversTab() {
  const me = useMe();
  const [key, setKey] = useState("");
  const [editing, setEditing] = useState<{ id: string; title: string } | null>(null);
  const q = useQuery({ queryKey: [...keys.packs, "covers"], queryFn: () => api<CoverStatus>("v1/admin/cover-search") });
  const job = useAction((body: { action: string; packId?: string }) => api("v1/admin/cover-search/jobs", { method: "POST", body }), { success: "ส่งงานแล้ว", invalidate: [keys.packs] });
  const saveKey = useAction((apiKey: string) => api("v1/admin/cover-search", { method: "POST", body: { apiKey } }), { success: "บันทึก API key แล้ว", invalidate: [keys.packs] });
  const d = q.data;
  const pending = d?.packs.filter((p) => ["missing", "local", "failed", "review"].includes(p.state)) ?? [];
  const write = can(me, "catalog.write");

  if (q.error) return <Panel><QueryError error={q.error} retry={() => void q.refetch()} /></Panel>;
  if (!d) return <Skeleton className="h-48" />;
  return (
    <div className="grid gap-6">
      <Panel>
        <PanelHeader
          title={`ค้นหาปกอัตโนมัติ (${d.provider})`}
          description={d.configured ? `ค้นหาได้วันละ ${d.dailyLimit} แพ็ก` : "ยังไม่ได้ตั้ง API key ค้นหาอัตโนมัติไม่ทำงาน"}
          actions={
            write ? (
              <>
                <Button size="sm" onClick={() => job.mutate({ action: "retry" })}>
                  <RefreshCw /> ลองใหม่ที่ล้มเหลว
                </Button>
                <Button size="sm" variant="primary" disabled={!d.configured} onClick={() => job.mutate({ action: "search" })}>
                  <Search /> ค้นหาตอนนี้
                </Button>
              </>
            ) : null
          }
        />
        <ul className="flex flex-wrap gap-2 p-4">
          {Object.entries(d.states).map(([s, n]) => (
            <li key={s}>
              <Badge tone={s === "failed" ? "destructive" : s === "verified" || s === "drive" || s === "archive" ? "success" : "neutral"}>
                {COVER_STATE[s] ?? s} <span className="num ml-1">{formatNumber(n)}</span>
              </Badge>
            </li>
          ))}
        </ul>
        {can(me, "settings.write") ? (
          <form
            className="flex flex-wrap items-end gap-2 border-t border-border p-4"
            onSubmit={(e) => {
              e.preventDefault();
              saveKey.mutate(key.trim(), { onSuccess: () => setKey("") });
            }}
          >
            <Field label={d.configured ? "เปลี่ยน Serper API key" : "Serper API key"} htmlFor="serper" hint="เก็บเข้ารหัสบนเซิร์ฟเวอร์ แสดงกลับไม่ได้">
              <Input id="serper" type="password" autoComplete="off" value={key} onChange={(e) => setKey(e.target.value)} className="w-80" />
            </Field>
            <Button type="submit" disabled={key.trim().length < 16} loading={saveKey.isPending}>
              บันทึก key
            </Button>
          </form>
        ) : null}
      </Panel>
      <Panel>
        <PanelHeader title="แพ็กที่ยังต้องจัดการปก" description={`${formatNumber(pending.length)} แพ็ก`} />
        {pending.length === 0 ? (
          <Empty title="ทุกแพ็กมีปกแล้ว" />
        ) : (
          <ul className="divide-y divide-border">
            {pending.slice(0, 300).map((p) => (
              <li key={p.id} className="flex items-center gap-3 px-4 py-2.5 text-[13px]">
                <Cover id={p.coverAssetId || null} title={p.title} size={32} />
                <span className="min-w-0 flex-1 truncate">
                  {p.title}
                  {p.error ? <span className="text-muted"> · {p.error}</span> : null}
                </span>
                <Badge tone={p.state === "failed" ? "destructive" : "neutral"}>{COVER_STATE[p.state] ?? p.state}</Badge>
                {write ? (
                  <Button size="sm" onClick={() => setEditing({ id: p.id, title: p.title })}>
                    ตั้งปก
                  </Button>
                ) : null}
              </li>
            ))}
          </ul>
        )}
      </Panel>
      <Dialog open={!!editing} onOpenChange={(open) => !open && setEditing(null)}>
        {editing ? (
          <DialogContent title={`ปกของ ${editing.title}`} wide>
            <CoverEditor key={editing.id} packId={editing.id} title={editing.title} />
          </DialogContent>
        ) : null}
      </Dialog>
    </div>
  );
}

/* ---------- Categories tab ---------- */

type Category = { id: string; name: string; parentId: string | null; count: number };

function CategoriesTab() {
  const me = useMe();
  const [name, setName] = useState("");
  const [parent, setParent] = useState("");
  const q = useQuery({ queryKey: [...keys.library, "categories"], queryFn: () => api<{ categories: Category[] }>("v1/admin/categories") });
  const create = useAction((v: { name: string; parentId: string | null }) => api("v1/admin/categories", { method: "POST", body: v }), { success: "เพิ่มหมวดหมู่แล้ว", invalidate: [keys.library] });
  const cats = q.data?.categories ?? [];
  const roots = cats.filter((c) => !c.parentId);
  return (
    <Panel>
      <PanelHeader title="หมวดหมู่" description="ใช้จัดกลุ่มเสียงในแอป กำหนดให้เสียงได้จากหน้า Audio Library" />
      {can(me, "catalog.write") ? (
        <form
          className="flex flex-wrap items-end gap-2 border-b border-border p-4"
          onSubmit={(e) => {
            e.preventDefault();
            create.mutate({ name: name.trim(), parentId: parent || null }, { onSuccess: () => setName("") });
          }}
        >
          <Field label="ชื่อหมวดหมู่ใหม่" htmlFor="c-name">
            <Input id="c-name" maxLength={80} value={name} onChange={(e) => setName(e.target.value)} className="w-64" />
          </Field>
          <Field label="อยู่ภายใต้" htmlFor="c-parent">
            <Select id="c-parent" value={parent} onChange={(e) => setParent(e.target.value)} className="w-52">
              <option value="">ระดับบนสุด</option>
              {roots.map((c) => (
                <option key={c.id} value={c.id}>
                  {c.name}
                </option>
              ))}
            </Select>
          </Field>
          <Button type="submit" disabled={!name.trim()} loading={create.isPending}>
            <Plus /> เพิ่ม
          </Button>
        </form>
      ) : null}
      {q.error ? (
        <QueryError error={q.error} retry={() => void q.refetch()} />
      ) : !q.data ? (
        <Skeleton className="m-4 h-32" />
      ) : cats.length === 0 ? (
        <Empty title="ยังไม่มีหมวดหมู่" />
      ) : (
        <ul className="grid gap-x-8 p-4 sm:grid-cols-2 xl:grid-cols-3">
          {roots.map((r) => (
            <li key={r.id} className="py-2 text-[13px]">
              <p className="flex justify-between font-medium">
                {r.name} <span className="num text-muted">{formatNumber(r.count)}</span>
              </p>
              <ul className="mt-1 grid gap-0.5 pl-3">
                {cats
                  .filter((c) => c.parentId === r.id)
                  .map((c) => (
                    <li key={c.id} className="flex justify-between text-muted">
                      {c.name} <span className="num">{formatNumber(c.count)}</span>
                    </li>
                  ))}
              </ul>
            </li>
          ))}
        </ul>
      )}
    </Panel>
  );
}

/* ---------- Artists tab ---------- */

interface Artist {
  slug: string;
  name: string;
  kind: "official" | "inspired";
  tagline: string;
  genres: string[];
  packIds: string[];
  published: boolean;
  [k: string]: unknown;
}

function ArtistsTab() {
  const me = useMe();
  const confirm = useConfirm();
  const [adding, setAdding] = useState(false);
  const [form, setForm] = useState({ slug: "", name: "", tagline: "" });
  const q = useQuery({ queryKey: keys.artists, queryFn: () => api<{ artists: Artist[] }>("v1/admin/artists") });
  const save = useAction((a: Partial<Artist> & { slug: string }) => api(`v1/admin/artists/${a.slug}`, { method: "PUT", body: a }), { success: "บันทึกศิลปินแล้ว", invalidate: [keys.artists] });
  const remove = useAction((slug: string) => api(`v1/admin/artists/${slug}`, { method: "DELETE" }), { success: "ลบศิลปินแล้ว", invalidate: [keys.artists] });
  const write = can(me, "catalog.write");

  return (
    <Panel>
      <PanelHeader
        title="ศิลปิน"
        description="หน้าศิลปินในแอป official ใช้รูปและลิงก์ได้ ส่วน inspired เป็นแนวเสียงที่ได้แรงบันดาลใจ"
        actions={
          write ? (
            <Button size="sm" variant="primary" onClick={() => setAdding(true)}>
              <Plus /> เพิ่มศิลปิน
            </Button>
          ) : null
        }
      />
      {q.error ? (
        <QueryError error={q.error} retry={() => void q.refetch()} />
      ) : !q.data ? (
        <Skeleton className="m-4 h-32" />
      ) : q.data.artists.length === 0 ? (
        <Empty title="ยังไม่มีศิลปิน" />
      ) : (
        <ul className="divide-y divide-border">
          {q.data.artists.map((a) => (
            <li key={a.slug} className="flex flex-wrap items-center gap-3 px-4 py-3 text-[13px]">
              <div className="min-w-0 flex-1">
                <p className="font-medium">
                  {a.name} <Badge className="ml-1">{a.kind}</Badge>
                </p>
                <p className="truncate text-muted">{[a.tagline, a.genres.join(", "), `${a.packIds.length} แพ็ก`].filter(Boolean).join(" · ")}</p>
              </div>
              <label className="flex items-center gap-2 text-muted">
                เผยแพร่
                <Switch label={`เผยแพร่ ${a.name}`} checked={a.published} disabled={!write} onCheckedChange={(published) => save.mutate({ ...a, published })} />
              </label>
              {write ? (
                <Button size="sm" variant="ghost" onClick={() => confirm.ask({ title: `ลบ ${a.name}`, description: "หน้าศิลปินนี้จะหายจากแอป แพ็กและเสียงไม่ถูกลบ", confirmLabel: "ลบ", destructive: true }, () => remove.mutateAsync(a.slug).then(() => undefined))}>
                  ลบ
                </Button>
              ) : null}
            </li>
          ))}
        </ul>
      )}
      <Dialog open={adding} onOpenChange={setAdding}>
        <DialogContent title="เพิ่มศิลปิน (inspired)" description="รายละเอียดอื่น เช่น แพ็กที่เกี่ยวข้อง แก้ต่อได้ใน desktop จนกว่าจะย้ายครบ">
          <form
            className="grid gap-4"
            onSubmit={(e) => {
              e.preventDefault();
              save.mutate({ slug: form.slug, name: form.name.trim(), tagline: form.tagline.trim(), kind: "inspired", published: false }, { onSuccess: () => (setAdding(false), setForm({ slug: "", name: "", tagline: "" })) });
            }}
          >
            <Field label="ชื่อ" htmlFor="a-name">
              <Input
                id="a-name"
                value={form.name}
                onChange={(e) => {
                  const name = e.target.value;
                  setForm((f) => ({ ...f, name, slug: f.slug && f.slug !== slugify(f.name) ? f.slug : slugify(name) }));
                }}
              />
            </Field>
            <Field label="Slug (ใช้ใน URL)" htmlFor="a-slug" error={form.slug && !/^[a-z0-9-]{2,48}$/.test(form.slug) ? "a-z 0-9 และ - ยาว 2–48" : undefined}>
              <Input id="a-slug" value={form.slug} onChange={(e) => setForm({ ...form, slug: e.target.value })} />
            </Field>
            <Field label="คำโปรย" htmlFor="a-tag">
              <Input id="a-tag" maxLength={140} value={form.tagline} onChange={(e) => setForm({ ...form, tagline: e.target.value })} />
            </Field>
            <div className="flex justify-end gap-2">
              <Button onClick={() => setAdding(false)}>ยกเลิก</Button>
              <Button type="submit" variant="primary" disabled={!form.name.trim() || !/^[a-z0-9-]{2,48}$/.test(form.slug)} loading={save.isPending}>
                บันทึก
              </Button>
            </div>
          </form>
        </DialogContent>
      </Dialog>
      {confirm.dialog}
    </Panel>
  );
}

function slugify(s: string) {
  return s
    .toLowerCase()
    .normalize("NFKD")
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 48);
}

function PacksPage() {
  const url = useUrlState();
  const tabs = [
    { value: "packs", label: "แพ็ก" },
    { value: "genres", label: "แนวเพลง" },
    { value: "covers", label: "ปก" },
    { value: "categories", label: "หมวดหมู่" },
    { value: "artists", label: "ศิลปิน" },
  ];
  const tab = tabs.some((t) => t.value === url.get("tab")) ? url.get("tab") : "packs";
  return (
    <>
      <PageHeader title="Sample Packs" description="แพ็กมาจากโฟลเดอร์และไฟล์ ZIP ใน Google Drive จัดการการเผยแพร่ ชื่อ ปก หมวดหมู่ และศิลปิน" />
      <Tabs value={tab} onValueChange={(v) => url.set({ tab: v === "packs" ? null : v })}>
        <div className="mb-6 border-b border-border">
          <TabsList items={tabs} />
        </div>
      </Tabs>
      {tab === "genres" ? <GenresTab /> : tab === "covers" ? <CoversTab /> : tab === "categories" ? <CategoriesTab /> : tab === "artists" ? <ArtistsTab /> : <PacksTab />}
    </>
  );
}

export default function Page() {
  return (
    <Suspense>
      <PacksPage />
    </Suspense>
  );
}
