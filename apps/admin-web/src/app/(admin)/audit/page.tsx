"use client";

import { useInfiniteQuery } from "@tanstack/react-query";
import { Download, Search } from "lucide-react";
import { Suspense, useState } from "react";
import { toast } from "sonner";
import { DataTable, type Column } from "@/components/data-table";
import { Empty, Mono, PageHeader, QueryError } from "@/components/page";
import { RangeSelect, useRange, useUrlState } from "@/components/range";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/field";
import { Drawer } from "@/components/ui/overlay";
import { Panel } from "@/components/ui/panel";
import { api, download } from "@/lib/api";
import { formatDateTime } from "@/lib/format";
import { can } from "@/lib/perms";
import { keys } from "@/lib/realtime/handlers";
import { useMe } from "@/providers/app-providers";

interface AuditEvent {
  id: string;
  actorId: string;
  actorEmail: string | null;
  action: string;
  targetId: string;
  before: unknown;
  after: unknown;
  reason: string;
  createdAt: number;
}

const columns: Column<AuditEvent>[] = [
  { id: "at", header: "เวลา", size: 170, cell: ({ row }) => <span className="num whitespace-nowrap">{formatDateTime(row.original.createdAt)}</span> },
  { id: "actor", header: "ผู้ทำ", size: 220, cell: ({ row }) => <span className="block truncate">{row.original.actorEmail ?? row.original.actorId}</span> },
  { id: "action", header: "การกระทำ", size: 220, cell: ({ row }) => <Mono>{row.original.action}</Mono> },
  { id: "target", header: "เป้าหมาย", size: 200, cell: ({ row }) => <Mono className="block truncate">{row.original.targetId || "–"}</Mono> },
  { id: "reason", header: "เหตุผล", cell: ({ row }) => <span className="block truncate text-muted">{row.original.reason || "–"}</span> },
];

function Json({ value }: { value: unknown }) {
  if (value === null || value === undefined) return <p className="text-[13px] text-muted">ไม่มี</p>;
  return <pre className="max-h-72 overflow-auto rounded-[var(--radius-control)] border border-border bg-surface-2 p-3 font-mono text-[12px] leading-relaxed">{JSON.stringify(value, null, 2)}</pre>;
}

function AuditPage() {
  const me = useMe();
  const url = useUrlState();
  const { from, to, days } = useRange(30);
  const filters = { actor: url.get("actor"), action: url.get("action"), target: url.get("target"), q: url.get("q") };
  const [draft, setDraft] = useState(filters);
  const [open, setOpen] = useState<AuditEvent | null>(null);

  const qs = new URLSearchParams({ from: String(from), to: String(to), limit: "200" });
  for (const [k, v] of Object.entries(filters)) if (v) qs.set(k, v);
  const list = useInfiniteQuery({
    queryKey: [...keys.audit, qs.toString()],
    initialPageParam: "",
    queryFn: ({ pageParam }) => api<{ events: AuditEvent[]; nextCursor: string | null }>(`v1/admin/audit?${qs}${pageParam ? `&cursor=${encodeURIComponent(pageParam)}` : ""}`),
    getNextPageParam: (last) => last.nextCursor ?? undefined,
  });
  const events = list.data?.pages.flatMap((p) => p.events) ?? [];

  const apply = (e: React.FormEvent) => {
    e.preventDefault();
    url.set({ actor: draft.actor.trim(), action: draft.action.trim(), target: draft.target.trim(), q: draft.q.trim() });
  };

  return (
    <>
      <PageHeader
        title="Audit Logs"
        description="บันทึกทุกการเปลี่ยนแปลงของผู้ดูแล แก้ไขหรือลบไม่ได้ ค่าที่เป็นความลับถูกปิดบังก่อนบันทึก"
        actions={
          <>
            <RangeSelect defaultDays={30} />
            {can(me, "audit.export") ? (
              <Button onClick={() => download(`v1/admin/audit/export.csv?${qs}`, `r9cloud-audit-${days}d.csv`).catch(() => toast.error("ส่งออกไม่สำเร็จ"))}>
                <Download /> ส่งออก CSV
              </Button>
            ) : null}
          </>
        }
      />
      <Panel>
        <form onSubmit={apply} className="grid gap-2 border-b border-border p-3 sm:grid-cols-2 xl:grid-cols-[1fr_1fr_1fr_1.4fr_auto]">
          <Input aria-label="ผู้ทำ (User ID)" placeholder="ผู้ทำ (User ID)" value={draft.actor} onChange={(e) => setDraft({ ...draft, actor: e.target.value })} />
          <Input aria-label="การกระทำ" placeholder="การกระทำ เช่น user. หรือ settings." value={draft.action} onChange={(e) => setDraft({ ...draft, action: e.target.value })} />
          <Input aria-label="เป้าหมาย" placeholder="เป้าหมาย (ID)" value={draft.target} onChange={(e) => setDraft({ ...draft, target: e.target.value })} />
          <Input aria-label="ค้นหา" placeholder="ค้นหาในเหตุผล อีเมล หรือการกระทำ" value={draft.q} onChange={(e) => setDraft({ ...draft, q: e.target.value })} />
          <Button type="submit">
            <Search /> กรอง
          </Button>
        </form>
        {list.error ? (
          <QueryError error={list.error} retry={() => void list.refetch()} />
        ) : (
          <DataTable label="Audit log" columns={columns} data={events} getRowId={(r) => r.id} loading={list.isPending} onRowClick={setOpen} empty={<Empty title="ไม่พบรายการ">ลองขยายช่วงเวลาหรือล้างตัวกรอง</Empty>} />
        )}
        {list.hasNextPage ? (
          <div className="border-t border-border p-3 text-center">
            <Button size="sm" onClick={() => void list.fetchNextPage()} loading={list.isFetchingNextPage}>
              โหลดเพิ่ม
            </Button>
          </div>
        ) : null}
      </Panel>
      <Drawer open={!!open} onOpenChange={(v) => !v && setOpen(null)} title={open?.action ?? ""} description={open ? formatDateTime(open.createdAt) : undefined}>
        {open ? (
          <div className="grid gap-5 text-[13px]">
            <dl className="grid gap-3">
              <div>
                <dt className="text-muted">ผู้ทำ</dt>
                <dd>
                  {open.actorEmail ?? "–"} <Mono>{open.actorId}</Mono>
                </dd>
              </div>
              <div>
                <dt className="text-muted">เป้าหมาย</dt>
                <dd>
                  <Mono>{open.targetId || "–"}</Mono>
                </dd>
              </div>
              <div>
                <dt className="text-muted">เหตุผล</dt>
                <dd className="whitespace-pre-line">{open.reason || "–"}</dd>
              </div>
            </dl>
            <section>
              <h3 className="mb-2 font-semibold">ก่อน</h3>
              <Json value={open.before} />
            </section>
            <section>
              <h3 className="mb-2 font-semibold">หลัง</h3>
              <Json value={open.after} />
            </section>
          </div>
        ) : null}
      </Drawer>
    </>
  );
}

export default function Page() {
  return (
    <Suspense>
      <AuditPage />
    </Suspense>
  );
}
