"use client";

import { useQuery } from "@tanstack/react-query";
import type { RowSelectionState } from "@tanstack/react-table";
import { Pause, Play, RefreshCw, Search } from "lucide-react";
import { Suspense, useEffect, useRef, useState } from "react";
import { useConfirm } from "@/components/confirm";
import { DataTable, type Column } from "@/components/data-table";
import { Empty, Mono, PageHeader, QueryError, Stat, StatRow } from "@/components/page";
import { useUrlState } from "@/components/range";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Field, Input, Select } from "@/components/ui/field";
import { Dialog, DialogContent, Drawer, Tabs, TabsList } from "@/components/ui/overlay";
import { Panel, PanelHeader } from "@/components/ui/panel";
import type { LibraryIssueSummary } from "@/features/types";
import { GenrePicker, useGenreOptions } from "@/features/genres/genre-picker";
import { api } from "@/lib/api";
import { formatNumber } from "@/lib/format";
import { useAction } from "@/lib/mutate";
import { can } from "@/lib/perms";
import { keys } from "@/lib/realtime/handlers";
import { useMe } from "@/providers/app-providers";

interface Asset {
  id: string;
  assetKind: "sample" | "preset";
  name: string;
  filename: string;
  pack: string;
  packId: string;
  genre: string;
  packGenre?: string;
  instrument: string;
  kind: string;
  bpm: number | null;
  key: string | null;
  tags: string[];
  overriddenFields: string[];
  duration?: number;
  classification?: { needsReview: boolean };
}
type Preview = { url: string };
const PAGE = 100;
/** Genre values that mean "not known yet": the pack still needs one. */
const NO_GENRE = ["", "uncategorized", "unknown", "other", "electronic"];
const missingGenre = (a: Asset) => !a.packGenre && NO_GENRE.includes(a.genre.trim().toLowerCase());

/* ---------- Preview player: one <audio> for the page, progressive from the preview CDN ---------- */

function usePlayer() {
  const audio = useRef<HTMLAudioElement | null>(null);
  const [playing, setPlaying] = useState<string | null>(null);
  useEffect(() => () => audio.current?.pause(), []);
  return {
    playing,
    toggle(id: string, url: string | undefined) {
      if (!url) return;
      audio.current ??= new Audio();
      const a = audio.current;
      if (playing === id) {
        a.pause();
        setPlaying(null);
        return;
      }
      a.src = url;
      a.onended = () => setPlaying(null);
      void a.play().then(() => setPlaying(id)).catch(() => setPlaying(null));
    },
  };
}

/* ---------- Metadata editor ---------- */

const FIELDS = ["name", "genre", "instrument", "bpm", "key", "tags"] as const;

function AssetDrawer({ asset, onClose }: { asset: Asset | null; onClose: () => void }) {
  const me = useMe();
  const write = can(me, "catalog.write");
  const genreOptions = useGenreOptions(write && !!asset);
  const [draft, setDraft] = useState({ name: "", genre: "", instrument: "", bpm: "", key: "", tags: "" });
  const [reason, setReason] = useState("");
  const [shown, setShown] = useState<string | null>(null);
  if (asset && shown !== asset.id) {
    setShown(asset.id);
    setDraft({ name: asset.name, genre: asset.genre, instrument: asset.instrument, bpm: asset.bpm?.toString() ?? "", key: asset.key ?? "", tags: asset.tags.join(", ") });
    setReason("");
  }
  const save = useAction(
    (patch: Record<string, unknown>) => api<Asset>(`v1/admin/assets/${asset?.id}/metadata`, { method: "PATCH", body: { patch, ...(reason.trim() ? { reason: reason.trim() } : {}) } }),
    { success: "บันทึก metadata แล้ว", invalidate: [keys.library] },
  );
  const reset = useAction((field: string) => api<Asset>(`v1/admin/assets/${asset?.id}/metadata`, { method: "PATCH", body: { resetFields: [field] } }), { success: "คืนค่าจากไฟล์ต้นฉบับแล้ว", invalidate: [keys.library] });
  if (!asset) return null;

  const sample = asset.assetKind === "sample";
  const patch: Record<string, unknown> = {};
  if (draft.name.trim() !== asset.name) patch.name = draft.name.trim();
  if (draft.genre.trim() !== asset.genre) patch.genre = draft.genre.trim();
  if (draft.instrument.trim() !== asset.instrument) patch.instrument = draft.instrument.trim();
  const tags = draft.tags.split(",").map((t) => t.trim()).filter(Boolean);
  if (tags.join("\n") !== asset.tags.join("\n")) patch.tags = tags;
  if (sample) {
    const bpm = draft.bpm.trim() ? Number(draft.bpm) : null;
    if (bpm !== asset.bpm) patch.bpm = bpm;
    const key = draft.key.trim() || null;
    if (key !== asset.key) patch.key = key;
  }
  const bpmBad = sample && draft.bpm.trim() !== "" && !(Number(draft.bpm) >= 20 && Number(draft.bpm) <= 400);
  const dirty = Object.keys(patch).length > 0;
  const label: Record<(typeof FIELDS)[number], string> = { name: "ชื่อ", genre: "แนวเพลง", instrument: "เครื่องดนตรี", bpm: "BPM", key: "คีย์", tags: "แท็ก (คั่นด้วย ,)" };

  return (
    <Drawer open onOpenChange={(v) => !v && onClose()} title={asset.name} description={`${asset.pack} · ${asset.filename}`}>
      <form
        className="grid gap-4"
        onSubmit={(e) => {
          e.preventDefault();
          if (dirty && !bpmBad) save.mutate(patch);
        }}
      >
        <fieldset disabled={!write} className="grid gap-4">
          {FIELDS.filter((f) => sample || (f !== "bpm" && f !== "key")).map((f) => (
            <Field
              key={f}
              label={label[f]}
              htmlFor={`m-${f}`}
              error={f === "bpm" && bpmBad ? "20–400" : undefined}
              hint={asset.overriddenFields.includes(f) ? "แก้ด้วยมือแล้ว" : f === "genre" && asset.packGenre ? "ใช้แนวตามแพ็ก" : undefined}
            >
              {f === "genre" ? (
                <Select id="m-genre" value={draft.genre} onChange={(e) => setDraft({ ...draft, genre: e.target.value })} disabled={!genreOptions.data}>
                  {!genreOptions.data?.genres.includes(draft.genre) && <option value={draft.genre}>{draft.genre || "รอระบุแนว"}</option>}
                  {genreOptions.data?.genres.map((genre) => <option key={genre} value={genre}>{genre}</option>)}
                </Select>
              ) : <Input id={`m-${f}`} value={draft[f]} inputMode={f === "bpm" ? "decimal" : undefined} onChange={(e) => setDraft({ ...draft, [f]: e.target.value })} />}
              {asset.overriddenFields.includes(f) && write ? (
                <button type="button" className="justify-self-start text-[12px] text-primary hover:underline" onClick={() => reset.mutate(f)}>
                  {f === "genre" ? "ใช้แนวตามแพ็ก" : "คืนค่าจากไฟล์ต้นฉบับ"}
                </button>
              ) : null}
            </Field>
          ))}
          <Field label="เหตุผล (ไม่บังคับ)" htmlFor="m-reason">
            <Input id="m-reason" maxLength={500} value={reason} onChange={(e) => setReason(e.target.value)} />
          </Field>
        </fieldset>
        <dl className="grid grid-cols-2 gap-3 text-[13px]">
          <div>
            <dt className="text-muted">ประเภท</dt>
            <dd>{sample ? asset.kind : "Preset"}</dd>
          </div>
          <div>
            <dt className="text-muted">ความยาว</dt>
            <dd className="num">{asset.duration ? `${asset.duration.toFixed(1)} วินาที` : "–"}</dd>
          </div>
          <div className="col-span-2">
            <dt className="text-muted">ID</dt>
            <dd>
              <Mono>{asset.id}</Mono>
            </dd>
          </div>
        </dl>
        {write ? (
          <div className="flex justify-end gap-2">
            <Button onClick={onClose}>ปิด</Button>
            <Button type="submit" variant="primary" disabled={!dirty || bpmBad} loading={save.isPending}>
              บันทึก
            </Button>
          </div>
        ) : null}
      </form>
    </Drawer>
  );
}

/* ---------- Assets tab ---------- */

function Assets() {
  const me = useMe();
  const url = useUrlState();
  const text = url.get("text");
  const kind = url.get("kind");
  const review = url.get("review");
  const offset = Number(url.get("offset")) || 0;
  const [draft, setDraft] = useState(text);
  const [open, setOpen] = useState<Asset | null>(null);
  const [selection, setSelection] = useState<RowSelectionState>({});
  const [bulkGenre, setBulkGenre] = useState("");
  const player = usePlayer();

  const qs = new URLSearchParams({ limit: String(PAGE), offset: String(offset) });
  if (text) qs.set("text", text);
  if (kind) qs.set("kind", kind);
  if (review) qs.set("review", review);
  const q = useQuery({ queryKey: [...keys.library, "assets", qs.toString()], queryFn: () => api<{ assets: Asset[]; total: number }>(`v1/admin/assets?${qs}`), placeholderData: (p) => p });
  const assets = q.data?.assets ?? [];
  const sampleIds = assets.filter((a) => a.assetKind === "sample").map((a) => a.id);
  const previews = useQuery({
    queryKey: [...keys.library, "previews", sampleIds.join(",")],
    queryFn: () => api<{ previews: Record<string, Preview> }>("v1/previews/lookup", { method: "POST", body: { ids: sampleIds } }),
    enabled: sampleIds.length > 0,
    staleTime: 10 * 60_000,
  });
  const ids = Object.keys(selection).filter((k) => selection[k]);
  const [genrePack, setGenrePack] = useState<{ id: string; title: string } | null>(null);
  const genreOptions = useGenreOptions(can(me, "catalog.write") && ids.length > 0);
  const bulk = useAction((genre: string) => api<{ updated: number }>("v1/admin/assets/metadata", { method: "PATCH", body: { ids, patch: { genre } } }), {
    success: (r) => `แก้ไข ${r.updated} รายการ`,
    invalidate: [keys.library],
  });

  const columns: Column<Asset>[] = [
    {
      id: "play",
      size: 48,
      header: () => <span className="sr-only">เล่น</span>,
      cell: ({ row }) => {
        const p = previews.data?.previews[row.original.id];
        const on = player.playing === row.original.id;
        return row.original.assetKind === "sample" ? (
          <button
            type="button"
            aria-label={on ? `หยุด ${row.original.name}` : `ฟัง ${row.original.name}`}
            disabled={!p}
            onClick={(e) => {
              e.stopPropagation();
              player.toggle(row.original.id, p?.url);
            }}
            className="grid size-7 place-items-center rounded-full border border-border text-muted hover:text-fg disabled:opacity-40"
          >
            {on ? <Pause className="size-3.5" /> : <Play className="size-3.5" />}
          </button>
        ) : null;
      },
    },
    {
      id: "name",
      header: "ชื่อ",
      cell: ({ row }) => (
        <span className="flex min-w-0 items-center gap-2">
          <span className="truncate">{row.original.name}</span>
          {row.original.classification?.needsReview ? <Badge tone="warning">ต้องตรวจ</Badge> : null}
          {row.original.assetKind === "preset" ? <Badge>Preset</Badge> : null}
        </span>
      ),
    },
    { id: "pack", header: "แพ็ก", size: 200, cell: ({ row }) => <span className="block truncate text-muted">{row.original.pack}</span> },
    {
      id: "genre",
      header: "แนว",
      size: 150,
      cell: ({ row }) =>
        missingGenre(row.original) && row.original.packId && can(me, "catalog.write") ? (
          <Button
            size="sm"
            variant="ghost"
            className="text-warning"
            onClick={(e) => {
              e.stopPropagation();
              setGenrePack({ id: row.original.packId, title: row.original.pack });
            }}
          >
            ตั้งแนวแพ็ก
          </Button>
        ) : (
          <span className="block truncate">{row.original.genre || "–"}</span>
        ),
    },
    { id: "instrument", header: "เครื่องดนตรี", size: 130, cell: ({ row }) => <span className="block truncate">{row.original.instrument || "–"}</span> },
    { id: "bpm", header: "BPM", size: 70, cell: ({ row }) => <span className="num">{row.original.bpm ?? "–"}</span> },
    { id: "key", header: "คีย์", size: 70, cell: ({ row }) => row.original.key ?? "–" },
  ];
  const total = q.data?.total ?? 0;

  return (
    <Panel>
      <div className="flex flex-wrap items-center gap-2 border-b border-border p-3">
        <form
          className="relative min-w-56 flex-1"
          onSubmit={(e) => {
            e.preventDefault();
            url.set({ text: draft.trim(), offset: null });
          }}
        >
          <Search className="pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2 text-subtle" />
          <Input aria-label="ค้นหาเสียง" placeholder="ชื่อ แพ็ก แนว หรือแท็ก แล้วกด Enter" value={draft} onChange={(e) => setDraft(e.target.value)} className="pl-8" />
        </form>
        <Select aria-label="ชนิด" value={kind} onChange={(e) => url.set({ kind: e.target.value, offset: null })} className="w-36">
          <option value="">ทุกชนิด</option>
          <option value="sample">เสียง</option>
          <option value="preset">Preset</option>
        </Select>
        <Select aria-label="การตรวจ" value={review} onChange={(e) => url.set({ review: e.target.value, offset: null })} className="w-40">
          <option value="">ทั้งหมด</option>
          <option value="true">ต้องตรวจ</option>
          <option value="false">ตรวจแล้ว</option>
        </Select>
      </div>
      {can(me, "catalog.write") && ids.length ? (
        <form
          className="flex flex-wrap items-center gap-2 border-b border-border bg-primary-soft/40 px-4 py-2 text-[13px]"
          onSubmit={(e) => {
            e.preventDefault();
            if (bulkGenre.trim()) bulk.mutate(bulkGenre.trim(), { onSuccess: () => (setSelection({}), setBulkGenre("")) });
          }}
        >
          <span>เลือก {ids.length} รายการ</span>
          <Select aria-label="แนวเพลงใหม่" value={bulkGenre} onChange={(e) => setBulkGenre(e.target.value)} className="h-8 w-48" disabled={!genreOptions.data}>
            <option value="">เลือกแนวเพลง</option>
            {genreOptions.data?.genres.map((genre) => <option key={genre} value={genre}>{genre}</option>)}
          </Select>
          <Button size="sm" type="submit" variant="primary" loading={bulk.isPending} disabled={!bulkGenre.trim() || ids.length > 200}>
            ใช้กับที่เลือก
          </Button>
          <Button size="sm" variant="ghost" onClick={() => setSelection({})}>
            ล้างการเลือก
          </Button>
        </form>
      ) : null}
      {q.error ? (
        <QueryError error={q.error} retry={() => void q.refetch()} />
      ) : (
        <>
        <Dialog open={!!genrePack} onOpenChange={(open) => !open && setGenrePack(null)}>
          {genrePack ? (
            <DialogContent title={`แนวเพลงของ ${genrePack.title}`} wide>
              <GenrePicker key={genrePack.id} packId={genrePack.id} current={[]} onSaved={() => setGenrePack(null)} />
            </DialogContent>
          ) : null}
        </Dialog>
        <DataTable label="เสียงในคลัง" columns={columns} data={assets} getRowId={(r) => r.id} loading={q.isPending} selectable={can(me, "catalog.write")} selection={selection} onSelectionChange={setSelection} onRowClick={setOpen} empty={<Empty title="ไม่พบเสียง">ลองเปลี่ยนคำค้นหรือตัวกรอง</Empty>} />
        </>
      )}
      <div className="flex items-center justify-between border-t border-border px-4 py-2.5 text-[13px] text-muted">
        <span className="num">{total ? `${formatNumber(offset + 1)}–${formatNumber(Math.min(offset + PAGE, total))} จาก ${formatNumber(total)}` : "0 รายการ"}</span>
        <span className="flex gap-2">
          <Button size="sm" disabled={offset === 0} onClick={() => url.set({ offset: offset - PAGE > 0 ? String(offset - PAGE) : null })}>
            ก่อนหน้า
          </Button>
          <Button size="sm" disabled={offset + PAGE >= total} onClick={() => url.set({ offset: String(offset + PAGE) })}>
            ถัดไป
          </Button>
        </span>
      </div>
      <AssetDrawer asset={open} onClose={() => setOpen(null)} />
    </Panel>
  );
}

/* ---------- Health tab ---------- */

type IssueType = "duplicate" | "failed" | "corrupt" | "missing";
type DuplicateGroup = { sha256: string; count: number; name: string; samples: { id: string; name: string; packTitle: string | null; status: string }[] };
type FailedItem = { jobId: string; kind: string; error: string; attempts: number; payload: string };
type SampleItem = { id: string; name: string; packId: string | null; status: string };

function Health() {
  const me = useMe();
  const confirm = useConfirm();
  const [type, setType] = useState<IssueType>("failed");
  const summary = useQuery({ queryKey: [...keys.library, "issues", "summary"], queryFn: () => api<LibraryIssueSummary>("v1/admin/library/issues") });
  const list = useQuery({ queryKey: [...keys.library, "issues", type], queryFn: () => api<{ items: unknown[] }>(`v1/admin/library/issues?type=${type}`) });
  const reindex = useAction((reason: string) => api<{ sources: number }>("v1/admin/library/reindex", { method: "POST", body: { reason } }), { success: (r) => `เริ่มสแกนใหม่ ${r.sources} แหล่ง`, invalidate: [keys.sources, keys.jobs] });
  const reanalyze = useAction((v: { ids: string[]; reason: string }) => api<{ requeued: number }>("v1/admin/library/reanalyze", { method: "POST", body: { sampleIds: v.ids, reason: v.reason } }), {
    success: (r) => `ส่งเข้าคิววิเคราะห์ใหม่ ${r.requeued} งาน`,
    invalidate: [keys.library, keys.jobs],
  });
  const s = summary.data;
  const cards: { type: IssueType; label: string; value: number | undefined }[] = [
    { type: "failed", label: "ประมวลผลล้มเหลว", value: s?.failedProcessing },
    { type: "duplicate", label: "ไฟล์ซ้ำ (กลุ่ม)", value: s?.duplicateGroups },
    { type: "corrupt", label: "ไฟล์เสีย", value: s?.corrupt },
    { type: "missing", label: "ไม่มีไฟล์ต้นฉบับ", value: s?.missingSource },
  ];

  return (
    <div className="grid gap-6">
      <StatRow>
        {cards.map((c) => (
          <button key={c.type} type="button" onClick={() => setType(c.type)} className="text-left" aria-pressed={type === c.type}>
            <Stat label={c.label} value={formatNumber(c.value)} tone={c.value ? "warning" : undefined} loading={summary.isPending} hint={type === c.type ? "กำลังแสดง" : "คลิกเพื่อดูรายการ"} />
          </button>
        ))}
      </StatRow>
      <Panel>
        <PanelHeader
          title={cards.find((c) => c.type === type)!.label}
          actions={
            can(me, "sources.manage") ? (
              <Button size="sm" onClick={() => confirm.ask({ title: "สแกนทุกแหล่งใหม่", description: "worker จะอ่านโฟลเดอร์ใน Drive ทั้งหมดอีกครั้ง ใช้เวลานานถ้าคลังใหญ่", confirmLabel: "เริ่มสแกน", reason: true }, (r) => reindex.mutateAsync(r).then(() => undefined))}>
                <RefreshCw /> สแกนคลังใหม่
              </Button>
            ) : null
          }
        />
        {list.error ? (
          <QueryError error={list.error} retry={() => void list.refetch()} />
        ) : !list.data ? null : list.data.items.length === 0 ? (
          <Empty title="ไม่มีปัญหาในหมวดนี้" />
        ) : type === "duplicate" ? (
          <ul className="divide-y divide-border">
            {(list.data.items as DuplicateGroup[]).map((g) => (
              <li key={g.sha256} className="px-4 py-3 text-[13px]">
                <p className="font-medium">
                  {g.name} <span className="text-muted">· {g.count} ไฟล์ที่เนื้อหาเหมือนกัน</span>
                </p>
                <ul className="mt-1 grid gap-0.5 text-muted">
                  {g.samples.map((m) => (
                    <li key={m.id}>
                      {m.packTitle ?? "ไม่มีแพ็ก"} / {m.name} <Badge className="ml-1">{m.status}</Badge>
                    </li>
                  ))}
                </ul>
              </li>
            ))}
          </ul>
        ) : type === "failed" ? (
          <ul className="divide-y divide-border">
            {(list.data.items as FailedItem[]).map((j) => (
              <li key={j.jobId} className="flex items-start gap-3 px-4 py-3 text-[13px]">
                <Badge tone="destructive">{j.kind}</Badge>
                <div className="min-w-0 flex-1">
                  <p className="break-words">{j.error || "ไม่มีข้อความ error"}</p>
                  <p className="text-[12px] text-subtle">
                    ลอง {j.attempts} ครั้ง · <Mono>{j.payload}</Mono>
                  </p>
                </div>
              </li>
            ))}
          </ul>
        ) : (
          <>
            {can(me, "jobs.manage") && type === "corrupt" ? (
              <div className="border-b border-border px-4 py-2">
                <Button
                  size="sm"
                  onClick={() => {
                    const ids = (list.data.items as SampleItem[]).slice(0, 500).map((i) => i.id);
                    confirm.ask({ title: `วิเคราะห์ใหม่ ${ids.length} ไฟล์`, description: "ส่งงาน derive, preview และ waveform ของไฟล์เหล่านี้เข้าคิวอีกครั้ง", confirmLabel: "ส่งเข้าคิว", reason: true }, (reason) => reanalyze.mutateAsync({ ids, reason }).then(() => undefined));
                  }}
                >
                  <RefreshCw /> วิเคราะห์ใหม่ทั้งหมดในหน้านี้
                </Button>
              </div>
            ) : null}
            <ul className="divide-y divide-border">
              {(list.data.items as SampleItem[]).map((i) => (
                <li key={i.id} className="flex items-center gap-3 px-4 py-2.5 text-[13px]">
                  <span className="min-w-0 flex-1 truncate">{i.name}</span>
                  <Badge>{i.status}</Badge>
                  <Mono>{i.id.slice(0, 12)}</Mono>
                </li>
              ))}
            </ul>
          </>
        )}
      </Panel>
      {confirm.dialog}
    </div>
  );
}

function LibraryPage() {
  const url = useUrlState();
  const tab = url.get("tab") === "issues" ? "issues" : "assets";
  return (
    <>
      <PageHeader title="Audio Library" description="เสียงและ preset ทั้งหมดในคลัง ฟังตัวอย่างจาก preview CDN โดยไม่ต้องโหลดไฟล์เต็ม" />
      <Tabs value={tab} onValueChange={(v) => url.set({ tab: v === "assets" ? null : v, offset: null })}>
        <div className="mb-6 border-b border-border">
          <TabsList items={[{ value: "assets", label: "เสียงทั้งหมด" }, { value: "issues", label: "สุขภาพคลัง" }]} />
        </div>
      </Tabs>
      {tab === "assets" ? <Assets /> : <Health />}
    </>
  );
}

export default function Page() {
  return (
    <Suspense>
      <LibraryPage />
    </Suspense>
  );
}
