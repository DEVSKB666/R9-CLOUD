"use client";

import { useQuery } from "@tanstack/react-query";
import type { RowSelectionState } from "@tanstack/react-table";
import { Ban, CheckCircle2, LogOut, Search } from "lucide-react";
import { Suspense, useState } from "react";
import { useUrlState } from "@/components/range";
import { useConfirm } from "@/components/confirm";
import { DataTable, type Column } from "@/components/data-table";
import { Empty, Mono, PageHeader, QueryError } from "@/components/page";
import { Badge, StatusBadge, type Tone } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input, Select } from "@/components/ui/field";
import { Drawer } from "@/components/ui/overlay";
import { Panel, Skeleton } from "@/components/ui/panel";
import type { Account, AccountDetail } from "@/features/types";
import { api } from "@/lib/api";
import { formatDateTime, formatNumber, formatRelative } from "@/lib/format";
import { useAction } from "@/lib/mutate";
import { can, ROLE_LABELS } from "@/lib/perms";
import { keys } from "@/lib/realtime/handlers";
import { useMe } from "@/providers/app-providers";

const STATUS: Record<string, { tone: Tone; label: string }> = {
  active: { tone: "success", label: "ใช้งาน" },
  pending: { tone: "warning", label: "รอยืนยัน" },
  suspended: { tone: "destructive", label: "ระงับ" },
};
const PAGE = 50;

const columns: Column<Account>[] = [
  {
    id: "email",
    header: "อีเมล",
    cell: ({ row }) => (
      <span className="flex min-w-0 items-center gap-2">
        <span className="truncate">{row.original.email}</span>
        {row.original.staffRole ? <Badge tone="primary">{ROLE_LABELS[row.original.staffRole] ?? row.original.staffRole}</Badge> : null}
      </span>
    ),
  },
  { id: "status", header: "สถานะ", size: 120, cell: ({ row }) => <StatusBadge {...(STATUS[row.original.status] ?? { tone: "neutral", label: row.original.status })} /> },
  { id: "sessions", header: "เซสชัน", size: 90, cell: ({ row }) => <span className="num">{formatNumber(row.original.activeSessions)}</span> },
  { id: "credits", header: "เครดิต", size: 100, cell: ({ row }) => <span className="num">{formatNumber(row.original.credits)}</span> },
  { id: "seen", header: "ใช้งานล่าสุด", size: 140, cell: ({ row }) => <span className="text-muted">{row.original.lastSeenAt ? formatRelative(row.original.lastSeenAt) : "–"}</span> },
  { id: "created", header: "สมัคร", size: 140, cell: ({ row }) => <span className="text-muted">{formatDateTime(row.original.createdAt)}</span> },
];

function AccountDrawer({ id, onClose }: { id: string | null; onClose: () => void }) {
  const me = useMe();
  const confirm = useConfirm();
  const q = useQuery({ queryKey: [...keys.accounts, "detail", id], queryFn: () => api<AccountDetail>(`v1/admin/accounts/${id}`), enabled: !!id });
  const invalidate = [keys.accounts, keys.sessions, keys.audit];
  const setStatus = useAction((v: { status: string; reason: string }) => api(`v1/admin/users/${id}/status`, { method: "PUT", body: v }), { success: "เปลี่ยนสถานะแล้ว", invalidate });
  const logoutAll = useAction((reason: string) => api<{ revoked: number }>(`v1/admin/users/${id}/logout-all`, { method: "POST", body: { reason } }), { success: (r) => `ออกจากระบบ ${r.revoked} เซสชัน`, invalidate });
  const revoke = useAction((v: { session: string; reason: string }) => api(`v1/admin/sessions/${v.session}/revoke`, { method: "POST", body: { reason: v.reason } }), { success: "ยกเลิกเซสชันแล้ว", invalidate });
  const d = q.data;
  const write = can(me, "users.write") && !d?.account.staffRole;

  return (
    <Drawer open={!!id} onOpenChange={(v) => !v && onClose()} title={d?.account.email ?? "บัญชีผู้ใช้"} description={d ? `สมัคร ${formatDateTime(d.account.createdAt)}` : undefined}>
      {q.error ? (
        <QueryError error={q.error} retry={() => void q.refetch()} />
      ) : !d ? (
        <Skeleton className="h-64" />
      ) : (
        <div className="grid gap-6">
          <dl className="grid grid-cols-2 gap-3 text-[13px]">
            <div>
              <dt className="text-muted">สถานะ</dt>
              <dd className="mt-1">
                <StatusBadge {...(STATUS[d.account.status] ?? { tone: "neutral", label: d.account.status })} />
              </dd>
            </div>
            <div>
              <dt className="text-muted">บทบาท</dt>
              <dd className="mt-1">{d.account.staffRole ? ROLE_LABELS[d.account.staffRole] : "ผู้ใช้ทั่วไป"}</dd>
            </div>
            <div>
              <dt className="text-muted">เครดิต</dt>
              <dd className="num mt-1">{formatNumber(d.account.credits)}</dd>
            </div>
            <div>
              <dt className="text-muted">License</dt>
              <dd className="num mt-1">{formatNumber(d.account.licenses)}</dd>
            </div>
            <div className="col-span-2">
              <dt className="text-muted">User ID</dt>
              <dd className="mt-1">
                <Mono>{d.account.id}</Mono>
              </dd>
            </div>
          </dl>
          {d.account.staffRole ? <p className="text-[13px] text-muted">บัญชีทีมงาน จัดการสถานะและเซสชันได้จากหน้า Security</p> : null}
          {write ? (
            <div className="flex flex-wrap gap-2">
              {d.account.status === "suspended" ? (
                <Button onClick={() => confirm.ask({ title: "เปิดใช้งานบัญชี", description: d.account.email, confirmLabel: "เปิดใช้งาน", reason: true }, (reason) => setStatus.mutateAsync({ status: "active", reason }).then(() => undefined))}>
                  <CheckCircle2 /> เปิดใช้งาน
                </Button>
              ) : (
                <Button
                  variant="destructive"
                  onClick={() => confirm.ask({ title: "ระงับบัญชี", description: `${d.account.email} จะใช้งานแอปไม่ได้จนกว่าจะเปิดใช้งานอีกครั้ง`, confirmLabel: "ระงับบัญชี", destructive: true, reason: true }, (reason) => setStatus.mutateAsync({ status: "suspended", reason }).then(() => undefined))}
                >
                  <Ban /> ระงับบัญชี
                </Button>
              )}
              <Button disabled={!d.sessions.length} onClick={() => confirm.ask({ title: "ออกจากระบบทุกอุปกรณ์", description: `ยกเลิก ${d.sessions.length} เซสชันของ ${d.account.email}`, confirmLabel: "ออกจากระบบทั้งหมด", reason: true }, (reason) => logoutAll.mutateAsync(reason).then(() => undefined))}>
                <LogOut /> ออกจากระบบทุกอุปกรณ์
              </Button>
            </div>
          ) : null}

          <section>
            <h3 className="mb-2 text-[13px] font-semibold">เซสชันที่ใช้งานอยู่</h3>
            {d.sessions.length === 0 ? (
              <p className="text-[13px] text-muted">ไม่มีเซสชันที่ยังไม่หมดอายุ</p>
            ) : (
              <ul className="divide-y divide-border rounded-[var(--radius-panel)] border border-border">
                {d.sessions.map((s) => (
                  <li key={s.id} className="flex items-center gap-3 px-3 py-2.5 text-[13px]">
                    <div className="min-w-0 flex-1">
                      <p>
                        {s.clientKind === "admin-web" ? "Admin Web" : "Desktop"} · {s.platform}
                        {s.mfa ? <Badge className="ml-2" tone="success">MFA</Badge> : null}
                      </p>
                      <p className="text-[12px] text-subtle">ใช้งานล่าสุด {s.lastSeenAt ? formatRelative(s.lastSeenAt) : "–"} · หมดอายุ {formatDateTime(s.expiresAt)}</p>
                    </div>
                    {write ? (
                      <Button size="sm" variant="ghost" onClick={() => confirm.ask({ title: "ยกเลิกเซสชัน", description: `อุปกรณ์ ${s.platform} จะต้องเข้าสู่ระบบใหม่`, confirmLabel: "ยกเลิกเซสชัน", reason: true }, (reason) => revoke.mutateAsync({ session: s.id, reason }).then(() => undefined))}>
                        ยกเลิก
                      </Button>
                    ) : null}
                  </li>
                ))}
              </ul>
            )}
          </section>

          <section>
            <h3 className="mb-2 text-[13px] font-semibold">ประวัติการเข้าสู่ระบบ</h3>
            {d.signIns.length === 0 ? (
              <p className="text-[13px] text-muted">ยังไม่มีประวัติ (เริ่มบันทึกตั้งแต่ติดตั้ง Admin Web)</p>
            ) : (
              <ul className="grid gap-1.5 text-[13px]">
                {d.signIns.slice(0, 15).map((e, i) => (
                  <li key={i} className="flex items-center gap-2">
                    {e.ok ? <Badge tone="success">สำเร็จ</Badge> : <Badge tone="destructive">ล้มเหลว</Badge>}
                    <span className="truncate">
                      {e.kind} · {e.clientKind} · {e.platform}
                    </span>
                    <span className="ml-auto shrink-0 text-subtle">{formatRelative(e.createdAt)}</span>
                  </li>
                ))}
              </ul>
            )}
          </section>

          <section>
            <h3 className="mb-2 text-[13px] font-semibold">กิจกรรมล่าสุด</h3>
            {d.activity.length === 0 ? (
              <p className="text-[13px] text-muted">ยังไม่มีการฟังหรือดาวน์โหลด</p>
            ) : (
              <ul className="grid gap-1.5 text-[13px]">
                {d.activity.slice(0, 20).map((a, i) => (
                  <li key={i} className="flex items-center gap-2">
                    <Badge>{a.kind === "stream" ? "ฟัง" : a.kind === "download" ? "ดาวน์โหลด" : a.kind}</Badge>
                    <span className="truncate">{a.sampleName ?? <span className="text-muted">เสียงที่ถูกลบ</span>}</span>
                    <span className="ml-auto shrink-0 text-subtle">{formatRelative(a.createdAt)}</span>
                  </li>
                ))}
              </ul>
            )}
          </section>
        </div>
      )}
      {confirm.dialog}
    </Drawer>
  );
}

function UsersPage() {
  const me = useMe();
  const confirm = useConfirm();
  const params = useUrlState();
  const setParams = params.set;
  const text = params.get("q") ?? "";
  const status = params.get("status") ?? "";
  const role = params.get("staff") ?? "";
  const sort = params.get("sort") ?? "newest";
  const offset = Number(params.get("offset") ?? 0) || 0;
  const open = params.get("id") || null;
  const [draft, setDraft] = useState(text);
  const [selection, setSelection] = useState<RowSelectionState>({});

  const qs = new URLSearchParams({ limit: String(PAGE), offset: String(offset), sort });
  if (text) qs.set("q", text);
  if (status) qs.set("status", status);
  if (role) qs.set("staff", role);
  const q = useQuery({ queryKey: [...keys.accounts, qs.toString()], queryFn: () => api<{ accounts: Account[]; total: number }>(`v1/admin/accounts?${qs}`), placeholderData: (prev) => prev });
  const ids = Object.keys(selection).filter((k) => selection[k]);
  const bulk = useAction((v: { action: string; reason: string }) => api<{ changed: string[]; skipped: string[] }>("v1/admin/accounts/bulk", { method: "POST", body: { ids, ...v } }), {
    success: (r) => `เปลี่ยน ${r.changed.length} บัญชี${r.skipped.length ? ` · ข้าม ${r.skipped.length} บัญชีทีมงาน` : ""}`,
    invalidate: [keys.accounts, keys.sessions],
  });
  const runBulk = (action: string, label: string, destructive = false) =>
    confirm.ask({ title: `${label} ${ids.length} บัญชี`, description: "บัญชีทีมงานและ Owner จะถูกข้าม", confirmLabel: label, destructive, reason: true }, (reason) => bulk.mutateAsync({ action, reason }).then(() => setSelection({})));

  const total = q.data?.total ?? 0;
  const write = can(me, "users.write");

  return (
    <>
      <PageHeader title="Users" description="บัญชีผู้ใช้ทั้งหมด ค้นหาด้วยอีเมลหรือ User ID" />
      <Panel>
        <div className="flex flex-wrap items-center gap-2 border-b border-border p-3">
          <form
            className="relative min-w-56 flex-1"
            onSubmit={(e) => {
              e.preventDefault();
              setParams({ q: draft.trim() || null, offset: null });
            }}
          >
            <Search className="pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2 text-subtle" />
            <Input aria-label="ค้นหาผู้ใช้" placeholder="อีเมลหรือ User ID แล้วกด Enter" value={draft} onChange={(e) => setDraft(e.target.value)} className="pl-8" />
          </form>
          <Select aria-label="สถานะ" value={status} onChange={(e) => setParams({ status: e.target.value || null, offset: null })} className="w-36">
            <option value="">ทุกสถานะ</option>
            <option value="active">ใช้งาน</option>
            <option value="pending">รอยืนยัน</option>
            <option value="suspended">ระงับ</option>
          </Select>
          <Select aria-label="ประเภท" value={role} onChange={(e) => setParams({ staff: e.target.value || null, offset: null })} className="w-36">
            <option value="">ทุกประเภท</option>
            <option value="true">ทีมงาน</option>
            <option value="false">ผู้ใช้ทั่วไป</option>
          </Select>
          <Select aria-label="เรียงตาม" value={sort} onChange={(e) => setParams({ sort: e.target.value === "newest" ? null : e.target.value, offset: null })} className="w-40">
            <option value="newest">สมัครล่าสุด</option>
            <option value="oldest">สมัครก่อน</option>
            <option value="lastSeen">ใช้งานล่าสุด</option>
            <option value="email">อีเมล A–Z</option>
          </Select>
        </div>
        {write && ids.length ? (
          <div className="flex flex-wrap items-center gap-2 border-b border-border bg-primary-soft/40 px-4 py-2 text-[13px]">
            <span>เลือก {ids.length} บัญชี</span>
            <Button size="sm" variant="destructive" onClick={() => runBulk("suspend", "ระงับ", true)}>
              ระงับ
            </Button>
            <Button size="sm" onClick={() => runBulk("activate", "เปิดใช้งาน")}>
              เปิดใช้งาน
            </Button>
            <Button size="sm" onClick={() => runBulk("logout", "ออกจากระบบ")}>
              ออกจากระบบ
            </Button>
            <Button size="sm" variant="ghost" onClick={() => setSelection({})}>
              ล้างการเลือก
            </Button>
          </div>
        ) : null}
        {q.error ? (
          <QueryError error={q.error} retry={() => void q.refetch()} />
        ) : (
          <DataTable
            label="บัญชีผู้ใช้"
            columns={columns}
            data={q.data?.accounts ?? []}
            getRowId={(r) => r.id}
            loading={q.isPending}
            selectable={write}
            selection={selection}
            onSelectionChange={setSelection}
            onRowClick={(r) => setParams({ id: r.id })}
            empty={<Empty title="ไม่พบบัญชี">{text ? `ไม่มีบัญชีที่ตรงกับ “${text}”` : "ลองเปลี่ยนตัวกรอง"}</Empty>}
          />
        )}
        <div className="flex items-center justify-between border-t border-border px-4 py-2.5 text-[13px] text-muted">
          <span className="num">{total ? `${formatNumber(offset + 1)}–${formatNumber(Math.min(offset + PAGE, total))} จาก ${formatNumber(total)}` : "0 รายการ"}</span>
          <span className="flex gap-2">
            <Button size="sm" disabled={offset === 0} onClick={() => setParams({ offset: offset - PAGE > 0 ? String(offset - PAGE) : null })}>
              ก่อนหน้า
            </Button>
            <Button size="sm" disabled={offset + PAGE >= total} onClick={() => setParams({ offset: String(offset + PAGE) })}>
              ถัดไป
            </Button>
          </span>
        </div>
      </Panel>
      <AccountDrawer id={open} onClose={() => setParams({ id: null })} />
      {confirm.dialog}
    </>
  );
}

export default function Page() {
  return (
    <Suspense>
      <UsersPage />
    </Suspense>
  );
}
