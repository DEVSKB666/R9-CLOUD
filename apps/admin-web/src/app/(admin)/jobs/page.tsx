"use client";

import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { RotateCcw, Ban, Search } from "lucide-react";
import { Suspense, useState } from "react";
import { useConfirm } from "@/components/confirm";
import { DataTable, type Column } from "@/components/data-table";
import { Mono, PageHeader, QueryError, Stat, StatRow } from "@/components/page";
import { useUrlState } from "@/components/range";
import { StatusBadge, type Tone } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input, Select } from "@/components/ui/field";
import { Drawer } from "@/components/ui/overlay";
import { Panel, PanelHeader } from "@/components/ui/panel";
import type { Job, JobStats } from "@/features/types";
import { api, newIdempotencyKey } from "@/lib/api";
import { formatDateTime, formatNumber, formatRelative } from "@/lib/format";
import { useAction } from "@/lib/mutate";
import { canNow } from "@/lib/perms";
import { keys } from "@/lib/realtime/handlers";
import { useMe } from "@/providers/app-providers";

const STATE: Record<Job["state"], { tone: Tone; label: string }> = {
  queued: { tone: "neutral", label: "รอคิว" },
  retry: { tone: "warning", label: "รอลองใหม่" },
  running: { tone: "primary", label: "กำลังทำ" },
  complete: { tone: "success", label: "เสร็จ" },
  failed: { tone: "destructive", label: "ล้มเหลว" },
  cancelled: { tone: "neutral", label: "ยกเลิกแล้ว" },
};

const KIND_LABEL: Record<string, string> = {
  "derive-v1": "Instant preview",
  preview: "Preview",
  "waveform-v3": "Waveform",
  zip: "แตกไฟล์ ZIP",
  "catalog-preview": "Catalog preview",
  cover: "Cover",
  import: "Import",
};

function JobsPage() {
  const me = useMe();
  const url = useUrlState();
  const kind = url.get("kind");
  const state = url.get("state");
  const [search, setSearch] = useState(url.get("q"));
  const [open, setOpen] = useState<Job | null>(null);
  const confirm = useConfirm();
  const manage = canNow(me, "jobs.manage");

  const stats = useQuery({ queryKey: keys.jobStats, queryFn: () => api<JobStats>("v1/admin/jobs/stats"), refetchInterval: 30_000 });
  const live = useQuery<{ kinds: JobStats["kinds"] }>({ queryKey: ["jobs", "live-stats"], queryFn: () => Promise.reject(new Error("live only")), enabled: false });
  const kinds = live.data?.kinds ?? stats.data?.kinds ?? [];
  const total = (s: string) => kinds.reduce((sum, k) => sum + (k.states[s] ?? 0), 0);

  const params = new URLSearchParams();
  if (kind) params.set("kind", kind);
  if (state) params.set("state", state);
  if (url.get("q")) params.set("q", url.get("q"));
  const list = useInfiniteQuery({
    queryKey: [...keys.jobs, "list", params.toString()],
    initialPageParam: "",
    queryFn: ({ pageParam }) => api<{ jobs: Job[]; nextCursor: string | null }>(`v1/admin/jobs?${params}${pageParam ? `&cursor=${encodeURIComponent(pageParam)}` : ""}&limit=200`),
    getNextPageParam: (last) => last.nextCursor ?? undefined,
  });
  const rows = list.data?.pages.flatMap((p) => p.jobs) ?? [];

  const act = useAction(
    ({ job, action }: { job: Job; action: "retry" | "cancel" }) => api<{ changed: boolean }>(`v1/admin/jobs/${encodeURIComponent(job.id)}/${action}`, { method: "POST", idempotencyKey: newIdempotencyKey() }),
    { success: (r) => (r.changed ? "อัปเดตงานแล้ว" : "งานอยู่ในสถานะนั้นอยู่แล้ว"), invalidate: [keys.jobs] },
  );
  const bulk = useAction((input: { kind: string; action: "retry-failed" | "cancel-queued"; reason: string }) => api<{ jobs: number }>("v1/admin/jobs/bulk", { method: "POST", body: input }), {
    success: (r) => `อัปเดต ${formatNumber(r.jobs)} งาน`,
    invalidate: [keys.jobs],
  });

  const columns: Column<Job>[] = [
    { id: "kind", header: "ประเภท", size: 150, cell: ({ row }) => KIND_LABEL[row.original.kind] ?? row.original.kind },
    { id: "state", header: "สถานะ", size: 120, cell: ({ row }) => <StatusBadge {...STATE[row.original.state]} /> },
    { id: "id", header: "Job", cell: ({ row }) => <Mono>{row.original.id}</Mono> },
    { id: "attempts", header: "ครั้งที่ลอง", size: 90, cell: ({ row }) => <span className="num">{row.original.attempts}</span> },
    { id: "error", header: "ข้อผิดพลาด", cell: ({ row }) => <span className="text-muted">{row.original.error || "–"}</span> },
    {
      id: "next",
      header: "ครั้งถัดไป",
      size: 140,
      cell: ({ row }) => <span className="text-muted">{row.original.state === "queued" || row.original.state === "retry" ? formatRelative(row.original.nextAttempt) : "–"}</span>,
    },
  ];

  return (
    <>
      <PageHeader title="Jobs" description="คิวงานเบื้องหลังทั้งหมด: preview, waveform, แตก ZIP, นำเข้า และ cover สถานะอัปเดตตามเหตุการณ์จากเซิร์ฟเวอร์" />
      <div className="grid gap-6">
        <StatRow>
          <Stat label="กำลังทำ" value={formatNumber(stats.data?.running)} loading={stats.isPending} />
          <Stat label="รอคิว" value={formatNumber(total("queued") + total("retry"))} loading={stats.isPending} />
          <Stat label="ล้มเหลว" value={formatNumber(total("failed"))} tone={total("failed") > 0 ? "destructive" : undefined} loading={stats.isPending} />
          <Stat label="เสร็จแล้ว" value={formatNumber(total("complete"))} loading={stats.isPending} />
        </StatRow>

        {kinds.length ? (
          <Panel>
            <PanelHeader title="แยกตามประเภท" />
            <div className="overflow-x-auto">
              <table className="w-full text-[13px]">
                <thead>
                  <tr className="text-left text-[12px] text-muted">
                    <th className="px-4 py-2 font-medium">ประเภท</th>
                    {["queued", "retry", "failed", "cancelled", "complete"].map((s) => (
                      <th key={s} className="px-3 py-2 text-right font-medium">
                        {STATE[s as Job["state"]].label}
                      </th>
                    ))}
                    {manage ? <th className="px-4 py-2" /> : null}
                  </tr>
                </thead>
                <tbody>
                  {kinds.map((k) => (
                    <tr key={k.kind} className="border-t border-border">
                      <td className="px-4 py-2">{KIND_LABEL[k.kind] ?? k.kind}</td>
                      {["queued", "retry", "failed", "cancelled", "complete"].map((s) => (
                        <td key={s} className={`num px-3 py-2 text-right ${s === "failed" && (k.states[s] ?? 0) > 0 ? "text-destructive" : ""}`}>
                          {formatNumber(k.states[s] ?? 0)}
                        </td>
                      ))}
                      {manage ? (
                        <td className="px-4 py-2 text-right whitespace-nowrap">
                          <Button
                            size="sm"
                            variant="ghost"
                            disabled={!(k.states.failed ?? 0)}
                            onClick={() =>
                              confirm.ask(
                                { title: `ลองงาน ${KIND_LABEL[k.kind] ?? k.kind} ที่ล้มเหลวใหม่`, description: `${formatNumber(k.states.failed ?? 0)} งานจะกลับเข้าคิว`, confirmLabel: "ลองใหม่ทั้งหมด", reason: true },
                                (reason) => bulk.mutateAsync({ kind: k.kind, action: "retry-failed", reason }).then(() => undefined),
                              )
                            }
                          >
                            <RotateCcw /> ลองใหม่
                          </Button>
                          <Button
                            size="sm"
                            variant="ghost"
                            disabled={!((k.states.queued ?? 0) + (k.states.retry ?? 0))}
                            onClick={() =>
                              confirm.ask(
                                { title: `ยกเลิกงาน ${KIND_LABEL[k.kind] ?? k.kind} ที่รอคิว`, description: "งานที่กำลังทำอยู่จะไม่ถูกยกเลิก ลองใหม่ภายหลังได้", confirmLabel: "ยกเลิกงานในคิว", destructive: true, reason: true },
                                (reason) => bulk.mutateAsync({ kind: k.kind, action: "cancel-queued", reason }).then(() => undefined),
                              )
                            }
                          >
                            <Ban /> ยกเลิก
                          </Button>
                        </td>
                      ) : null}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </Panel>
        ) : null}

        <Panel>
          <PanelHeader
            title="รายการงาน"
            actions={
              <>
                <form
                  className="relative"
                  onSubmit={(e) => {
                    e.preventDefault();
                    url.set({ q: search.trim() || null });
                  }}
                >
                  <Search className="pointer-events-none absolute top-2.5 left-2.5 size-4 text-subtle" />
                  <Input aria-label="ค้นหา Job ID" placeholder="ค้นหา Job ID" value={search} onChange={(e) => setSearch(e.target.value)} className="w-52 pl-8" />
                </form>
                <Select aria-label="ประเภท" value={kind} onChange={(e) => url.set({ kind: e.target.value || null })} className="w-40">
                  <option value="">ทุกประเภท</option>
                  {kinds.map((k) => (
                    <option key={k.kind} value={k.kind}>
                      {KIND_LABEL[k.kind] ?? k.kind}
                    </option>
                  ))}
                </Select>
                <Select aria-label="สถานะ" value={state} onChange={(e) => url.set({ state: e.target.value || null })} className="w-36">
                  <option value="">ทุกสถานะ</option>
                  {Object.entries(STATE).map(([value, s]) => (
                    <option key={value} value={value}>
                      {s.label}
                    </option>
                  ))}
                </Select>
              </>
            }
          />
          {list.error ? (
            <QueryError error={list.error} retry={() => void list.refetch()} />
          ) : (
            <>
              <DataTable label="รายการงาน" columns={columns} data={rows} getRowId={(r) => r.id} loading={list.isPending} onRowClick={setOpen} empty={<p className="px-4 py-10 text-center text-[13px] text-muted">ไม่มีงานที่ตรงกับตัวกรอง</p>} />
              {list.hasNextPage ? (
                <div className="border-t border-border p-3 text-center">
                  <Button size="sm" onClick={() => void list.fetchNextPage()} loading={list.isFetchingNextPage}>
                    โหลดเพิ่ม
                  </Button>
                </div>
              ) : null}
            </>
          )}
        </Panel>
      </div>

      <Drawer open={!!open} onOpenChange={(v) => !v && setOpen(null)} title={open ? (KIND_LABEL[open.kind] ?? open.kind) : ""} description={open?.id}>
        {open ? (
          <div className="grid gap-5 text-[13px]">
            <StatusBadge {...STATE[open.state]} />
            <dl className="grid grid-cols-[140px_1fr] gap-x-4 gap-y-2">
              <dt className="text-muted">Job ID</dt>
              <dd className="break-all">
                <Mono>{open.id}</Mono>
              </dd>
              <dt className="text-muted">ครั้งที่ลอง</dt>
              <dd className="num">{open.attempts}</dd>
              <dt className="text-muted">กำหนดครั้งถัดไป</dt>
              <dd>{formatDateTime(open.nextAttempt)}</dd>
              <dt className="text-muted">Lease</dt>
              <dd>{open.leaseExpiresAt ? `หมดอายุ ${formatRelative(open.leaseExpiresAt)}` : "–"}</dd>
              <dt className="text-muted">Payload</dt>
              <dd className="break-all">
                <Mono>{open.payload || "–"}</Mono>
              </dd>
            </dl>
            {open.error ? <pre className="overflow-x-auto rounded-[var(--radius-control)] border border-border bg-bg p-3 font-mono text-[12px] whitespace-pre-wrap text-destructive">{open.error}</pre> : null}
            {manage ? (
              <div className="flex gap-2">
                <Button variant="primary" disabled={!["failed", "cancelled", "retry"].includes(open.state)} loading={act.isPending} onClick={() => act.mutate({ job: open, action: "retry" }, { onSuccess: () => setOpen(null) })}>
                  <RotateCcw /> ลองใหม่
                </Button>
                <Button disabled={!["queued", "retry"].includes(open.state)} loading={act.isPending} onClick={() => act.mutate({ job: open, action: "cancel" }, { onSuccess: () => setOpen(null) })}>
                  <Ban /> ยกเลิก
                </Button>
              </div>
            ) : (
              <p className="text-muted">บทบาทของคุณดูได้อย่างเดียว ต้องมีสิทธิ์ jobs.manage เพื่อสั่งงาน</p>
            )}
          </div>
        ) : null}
      </Drawer>
      {confirm.dialog}
    </>
  );
}

export default function Page() {
  return (
    <Suspense>
      <JobsPage />
    </Suspense>
  );
}
