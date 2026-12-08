"use client";

import { useInfiniteQuery, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { KeyRound, RefreshCw, ShieldAlert, ShieldCheck, UserPlus } from "lucide-react";
import { Suspense, useState } from "react";
import { toast } from "sonner";
import { useConfirm } from "@/components/confirm";
import { Empty, Mono, PageHeader, QueryError } from "@/components/page";
import { useUrlState } from "@/components/range";
import { Badge, StatusBadge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Field, Input, Select } from "@/components/ui/field";
import { Dialog, DialogContent, Tabs, TabsList } from "@/components/ui/overlay";
import { Panel, PanelHeader, Skeleton } from "@/components/ui/panel";
import { api, ApiError, csrfToken } from "@/lib/api";
import { formatDateTime, formatRelative } from "@/lib/format";
import { errorMessage, useAction } from "@/lib/mutate";
import { can, canNow, ROLE_LABELS } from "@/lib/perms";
import { keys } from "@/lib/realtime/handlers";
import { useMe } from "@/providers/app-providers";

type Member = { userId: string; email: string; role: string; status?: string; mfa?: boolean; createdAt: number | null; updatedAt?: number };
type Session = { id: string; userId: string; email: string; clientKind: string; userAgent: string; ipHash: string; createdAt: number | null; lastSeenAt: number | null; expiresAt: number; mfa: boolean };
type AuthEvent = { id: string; userId: string | null; email: string | null; kind: string; ok: boolean; clientKind: string; ipHash: string; userAgent: string; detail: string; createdAt: number };

const ASSIGNABLE = ["administrator", "content_manager", "support", "viewer"] as const;

function platform(ua: string): string {
  if (/Mac OS X|Macintosh/i.test(ua)) return "macOS";
  if (/Windows/i.test(ua)) return "Windows";
  if (/Linux/i.test(ua)) return "Linux";
  return ua ? "อื่นๆ" : "ไม่ทราบ";
}

/* ---------- MFA ---------- */

function MfaPanel() {
  const me = useMe();
  const client = useQueryClient();
  const confirm = useConfirm();
  const [setup, setSetup] = useState<{ secret: string; otpauthUri: string } | null>(null);
  const [code, setCode] = useState("");
  const [recovery, setRecovery] = useState<string[]>([]);
  const start = useMutation({ mutationFn: () => api<{ secret: string; otpauthUri: string }>("v1/admin/mfa/setup", { method: "POST" }), onSuccess: setSetup, onError: (e) => toast.error(errorMessage(e)) });
  const verify = useMutation({
    mutationFn: async () => {
      const res = await fetch("/api/auth/mfa/verify", { method: "POST", credentials: "same-origin", headers: { "content-type": "application/json", "x-csrf-token": await csrfToken() }, body: JSON.stringify({ code }) });
      const data = (await res.json().catch(() => ({}))) as { recoveryCodes?: string[]; code?: string; error?: string };
      if (!res.ok) throw new ApiError(res.status, data.code ?? "MFA_FAILED", data.error ?? "รหัสไม่ถูกต้อง");
      return data.recoveryCodes ?? [];
    },
    onSuccess: (codes) => {
      setRecovery(codes);
      setSetup(null);
      setCode("");
      toast.success("ยืนยัน MFA แล้ว");
      void client.invalidateQueries({ queryKey: keys.me });
    },
    onError: (e) => toast.error(errorMessage(e)),
  });
  const disable = useAction((reason: string) => api("v1/admin/mfa/disable", { method: "POST", body: { reason } }), { success: "ปิด MFA แล้ว", invalidate: [keys.me] });
  if (!me) return null;

  const codeForm = (
    <form
      className="flex flex-wrap items-end gap-2"
      onSubmit={(e) => {
        e.preventDefault();
        verify.mutate();
      }}
    >
      <Field label="รหัส 6 หลักจากแอป Authenticator หรือ recovery code" htmlFor="mfa-code">
        <Input id="mfa-code" inputMode="numeric" autoComplete="one-time-code" value={code} onChange={(e) => setCode(e.target.value)} className="w-56" />
      </Field>
      <Button type="submit" variant="primary" loading={verify.isPending} disabled={code.trim().length < 6}>
        ยืนยัน
      </Button>
    </form>
  );

  return (
    <div className="grid gap-6">
      <Panel>
        <PanelHeader
          title="การยืนยันตัวตนสองขั้น (MFA)"
          description="การจัดการทีมงาน การเผยแพร่ release และการขอกู้คืน backup ต้องใช้เซสชันที่ยืนยัน MFA แล้ว"
          actions={me.mfa.enabled ? <StatusBadge tone="success" label="เปิดอยู่" /> : <StatusBadge tone="warning" label="ยังไม่เปิด" />}
        />
        <div className="grid gap-4 p-4 text-[13px]">
          {me.mfa.enabled ? (
            <>
              <p>{me.mfa.verified ? "เซสชันนี้ยืนยัน MFA แล้ว" : "เซสชันนี้ยังไม่ได้ยืนยัน MFA ใส่รหัสเพื่อปลดล็อกงานที่ต้องใช้ MFA"}</p>
              {!me.mfa.verified ? codeForm : null}
              <div>
                <Button variant="ghost" onClick={() => confirm.ask({ title: "ปิด MFA", description: "บัญชีนี้จะทำงานที่ต้องใช้ MFA ไม่ได้จนกว่าจะตั้งค่าใหม่", confirmLabel: "ปิด MFA", destructive: true, reason: true }, (r) => disable.mutateAsync(r).then(() => undefined))}>
                  ปิด MFA
                </Button>
              </div>
            </>
          ) : setup ? (
            <>
              <ol className="grid list-decimal gap-2 pl-5">
                <li>เปิดแอป Authenticator (เช่น 1Password, Google Authenticator) แล้วเลือกเพิ่มบัญชีด้วยการใส่คีย์เอง</li>
                <li>
                  ใส่คีย์นี้ ชนิด Time-based 6 หลัก: <Mono className="text-[13px] select-all">{setup.secret}</Mono>
                </li>
                <li>
                  หรือเปิดลิงก์นี้บนอุปกรณ์ที่มีแอป:{" "}
                  <a href={setup.otpauthUri} className="text-primary hover:underline">
                    เพิ่มใน Authenticator
                  </a>
                </li>
                <li>ใส่รหัส 6 หลักที่แอปแสดงเพื่อยืนยัน</li>
              </ol>
              {codeForm}
            </>
          ) : (
            <div>
              <Button variant="primary" onClick={() => start.mutate()} loading={start.isPending}>
                <KeyRound /> ตั้งค่า MFA
              </Button>
            </div>
          )}
        </div>
      </Panel>
      <Dialog open={recovery.length > 0} onOpenChange={(v) => !v && setRecovery([])}>
        <DialogContent title="Recovery codes" description="เก็บไว้ในที่ปลอดภัย ใช้แทนรหัสจากแอปได้ครั้งละหนึ่งรหัส จะแสดงเพียงครั้งเดียว">
          <ul className="grid grid-cols-2 gap-2 font-mono text-[13px] select-all">
            {recovery.map((c) => (
              <li key={c} className="rounded-[var(--radius-control)] border border-border px-2 py-1.5 text-center">
                {c}
              </li>
            ))}
          </ul>
          <div className="mt-4 flex justify-end gap-2">
            <Button onClick={() => void navigator.clipboard.writeText(recovery.join("\n")).then(() => toast.success("คัดลอกแล้ว"))}>คัดลอก</Button>
            <Button variant="primary" onClick={() => setRecovery([])}>
              บันทึกแล้ว
            </Button>
          </div>
        </DialogContent>
      </Dialog>
      {confirm.dialog}
    </div>
  );
}

/* ---------- Members ---------- */

function MembersPanel() {
  const me = useMe();
  const confirm = useConfirm();
  const [adding, setAdding] = useState(false);
  const [userId, setUserId] = useState("");
  const [role, setRole] = useState<string>("viewer");
  const q = useQuery({ queryKey: keys.members, queryFn: () => api<{ members: Member[] }>("v1/admin/members") });
  const isOwner = me?.role === "owner";
  const setMember = useAction((v: { user: string; role: string; reason: string }) => api(`v1/admin/members/${v.user}`, { method: "PUT", body: { role: v.role, reason: v.reason } }), { success: "บันทึกบทบาทแล้ว", invalidate: [keys.members, keys.accounts] });
  const remove = useAction((v: { user: string; reason: string }) => api(`v1/admin/members/${v.user}/remove`, { method: "POST", body: { reason: v.reason } }), { success: "นำออกจากทีมแล้ว", invalidate: [keys.members, keys.accounts] });

  return (
    <Panel>
      <PanelHeader
        title="ทีมงานและบทบาท"
        description={isOwner ? "เฉพาะ Owner เปลี่ยนบทบาทได้ ผู้ใช้ต้องเคยเข้าสู่ระบบแล้ว" : "เฉพาะ Owner เปลี่ยนบทบาทได้"}
        actions={
          isOwner ? (
            <Button size="sm" variant="primary" onClick={() => setAdding(true)}>
              <UserPlus /> เพิ่มทีมงาน
            </Button>
          ) : null
        }
      />
      {q.error ? (
        <QueryError error={q.error} retry={() => void q.refetch()} />
      ) : !q.data ? (
        <Skeleton className="m-4 h-32" />
      ) : (
        <div className="overflow-x-auto">
          <table className="w-full text-[13px]">
            <thead>
              <tr className="text-left text-[12px] text-muted">
                <th className="px-4 py-2 font-medium">อีเมล</th>
                <th className="px-3 py-2 font-medium">บทบาท</th>
                <th className="px-3 py-2 font-medium">MFA</th>
                <th className="px-3 py-2 font-medium">เพิ่มเมื่อ</th>
                {isOwner ? <th className="px-4 py-2" /> : null}
              </tr>
            </thead>
            <tbody>
              {q.data.members.map((m) => (
                <tr key={m.userId} className="border-t border-border">
                  <td className="px-4 py-2.5">
                    {m.email}
                    {m.status && m.status !== "active" ? <Badge className="ml-2" tone="destructive">{m.status}</Badge> : null}
                  </td>
                  <td className="px-3 py-2.5">
                    {isOwner && m.role !== "owner" ? (
                      <Select
                        aria-label={`บทบาทของ ${m.email}`}
                        value={m.role}
                        className="h-8 w-44"
                        onChange={(e) => {
                          const next = e.target.value;
                          confirm.ask({ title: `เปลี่ยนบทบาทเป็น ${ROLE_LABELS[next]}`, description: m.email, confirmLabel: "เปลี่ยนบทบาท", reason: true }, (reason) => setMember.mutateAsync({ user: m.userId, role: next, reason }).then(() => undefined));
                        }}
                      >
                        {ASSIGNABLE.map((r) => (
                          <option key={r} value={r}>
                            {ROLE_LABELS[r]}
                          </option>
                        ))}
                      </Select>
                    ) : (
                      <Badge tone={m.role === "owner" ? "primary" : "neutral"}>{ROLE_LABELS[m.role] ?? m.role}</Badge>
                    )}
                  </td>
                  <td className="px-3 py-2.5">{m.role === "owner" ? "–" : m.mfa ? <Badge tone="success">เปิด</Badge> : <Badge tone="warning">ปิด</Badge>}</td>
                  <td className="px-3 py-2.5 text-muted">{m.createdAt ? formatDateTime(m.createdAt) : "ตั้งจากเซิร์ฟเวอร์"}</td>
                  {isOwner ? (
                    <td className="px-4 py-2.5 text-right">
                      {m.role !== "owner" ? (
                        <Button size="sm" variant="ghost" onClick={() => confirm.ask({ title: "นำออกจากทีม", description: `${m.email} จะกลับเป็นผู้ใช้ทั่วไป และเซสชัน Admin Web จะถูกยกเลิก`, confirmLabel: "นำออก", destructive: true, reason: true }, (reason) => remove.mutateAsync({ user: m.userId, reason }).then(() => undefined))}>
                          นำออก
                        </Button>
                      ) : null}
                    </td>
                  ) : null}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      <Dialog open={adding} onOpenChange={setAdding}>
        <DialogContent title="เพิ่มทีมงาน" description="คัดลอก User ID จากหน้า Users">
          <form
            className="grid gap-4"
            onSubmit={(e) => {
              e.preventDefault();
              const user = userId.trim();
              setAdding(false);
              confirm.ask({ title: `ให้บทบาท ${ROLE_LABELS[role]}`, description: user, confirmLabel: "เพิ่มทีมงาน", reason: true }, (reason) =>
                setMember.mutateAsync({ user, role, reason }).then(() => setUserId("")),
              );
            }}
          >
            <Field label="User ID" htmlFor="m-user">
              <Input id="m-user" value={userId} onChange={(e) => setUserId(e.target.value)} placeholder="xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx" />
            </Field>
            <Field label="บทบาท" htmlFor="m-role">
              <Select id="m-role" value={role} onChange={(e) => setRole(e.target.value)}>
                {ASSIGNABLE.map((r) => (
                  <option key={r} value={r}>
                    {ROLE_LABELS[r]}
                  </option>
                ))}
              </Select>
            </Field>
            <div className="flex justify-end gap-2">
              <Button onClick={() => setAdding(false)}>ยกเลิก</Button>
              <Button type="submit" variant="primary" disabled={!/^[0-9a-f-]{36}$/i.test(userId.trim())}>
                ถัดไป
              </Button>
            </div>
          </form>
        </DialogContent>
      </Dialog>
      {confirm.dialog}
    </Panel>
  );
}

/* ---------- Sessions ---------- */

function SessionsPanel() {
  const me = useMe();
  const confirm = useConfirm();
  const all = can(me, "users.read");
  const [client, setClient] = useState("");
  const qs = new URLSearchParams({ limit: "500" });
  if (!all && me) qs.set("user", me.userId);
  if (client) qs.set("client", client);
  const q = useQuery({ queryKey: [...keys.sessions, qs.toString()], queryFn: () => api<{ sessions: Session[] }>(`v1/admin/sessions?${qs}`), enabled: !!me });
  const revoke = useAction((v: { id: string; reason: string }) => api(`v1/admin/sessions/${v.id}/revoke`, { method: "POST", body: { reason: v.reason } }), { success: "ยกเลิกเซสชันแล้ว", invalidate: [keys.sessions, keys.accounts] });

  return (
    <Panel>
      <PanelHeader
        title={all ? "เซสชันที่ใช้งานอยู่" : "เซสชันของคุณ"}
        actions={
          <Select aria-label="ประเภทแอป" value={client} onChange={(e) => setClient(e.target.value)} className="h-8 w-40">
            <option value="">ทุกแอป</option>
            <option value="desktop">Desktop</option>
            <option value="admin-web">Admin Web</option>
          </Select>
        }
      />
      {q.error ? (
        <QueryError error={q.error} retry={() => void q.refetch()} />
      ) : !q.data ? (
        <Skeleton className="m-4 h-32" />
      ) : q.data.sessions.length === 0 ? (
        <Empty title="ไม่มีเซสชันที่ยังไม่หมดอายุ" />
      ) : (
        <div className="overflow-x-auto">
          <table className="w-full text-[13px]">
            <thead>
              <tr className="text-left text-[12px] text-muted">
                <th className="px-4 py-2 font-medium">ผู้ใช้</th>
                <th className="px-3 py-2 font-medium">แอป</th>
                <th className="px-3 py-2 font-medium">ใช้งานล่าสุด</th>
                <th className="px-3 py-2 font-medium">หมดอายุ</th>
                <th className="px-3 py-2 font-medium">IP (hash)</th>
                <th className="px-4 py-2" />
              </tr>
            </thead>
            <tbody>
              {q.data.sessions.map((s) => (
                <tr key={s.id} className="border-t border-border">
                  <td className="max-w-64 truncate px-4 py-2.5">{s.email}</td>
                  <td className="px-3 py-2.5">
                    {s.clientKind === "admin-web" ? "Admin Web" : "Desktop"} · {platform(s.userAgent)}
                    {s.mfa ? <Badge className="ml-2" tone="success">MFA</Badge> : null}
                  </td>
                  <td className="px-3 py-2.5 text-muted">{s.lastSeenAt ? formatRelative(s.lastSeenAt) : "–"}</td>
                  <td className="px-3 py-2.5 text-muted">{formatDateTime(s.expiresAt)}</td>
                  <td className="px-3 py-2.5">
                    <Mono>{s.ipHash ? s.ipHash.slice(0, 10) : "–"}</Mono>
                  </td>
                  <td className="px-4 py-2.5 text-right">
                    <Button size="sm" variant="ghost" onClick={() => confirm.ask({ title: "ยกเลิกเซสชัน", description: `${s.email} บนอุปกรณ์นี้จะต้องเข้าสู่ระบบใหม่`, confirmLabel: "ยกเลิกเซสชัน", reason: true }, (reason) => revoke.mutateAsync({ id: s.id, reason }).then(() => undefined))}>
                      ยกเลิก
                    </Button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {confirm.dialog}
    </Panel>
  );
}

/* ---------- Auth events ---------- */

function AuthEventsPanel() {
  const [kind, setKind] = useState("");
  const [ok, setOk] = useState("");
  const qs = new URLSearchParams({ limit: "100" });
  if (kind) qs.set("kind", kind);
  if (ok) qs.set("ok", ok);
  const list = useInfiniteQuery({
    queryKey: [...keys.sessions, "auth-events", qs.toString()],
    initialPageParam: "",
    queryFn: ({ pageParam }) => api<{ events: AuthEvent[]; nextCursor: string | null }>(`v1/admin/auth-events?${qs}${pageParam ? `&cursor=${encodeURIComponent(pageParam)}` : ""}`),
    getNextPageParam: (last) => last.nextCursor ?? undefined,
  });
  const events = list.data?.pages.flatMap((p) => p.events) ?? [];
  return (
    <Panel>
      <PanelHeader
        title="ประวัติการยืนยันตัวตน"
        description="การเข้าสู่ระบบ ออกจากระบบ และ MFA ของทุกบัญชี IP ถูกเก็บเป็น hash"
        actions={
          <>
            <Select aria-label="ประเภท" value={kind} onChange={(e) => setKind(e.target.value)} className="h-8 w-36">
              <option value="">ทุกประเภท</option>
              <option value="login">เข้าสู่ระบบ</option>
              <option value="logout">ออกจากระบบ</option>
              <option value="mfa">MFA</option>
            </Select>
            <Select aria-label="ผล" value={ok} onChange={(e) => setOk(e.target.value)} className="h-8 w-32">
              <option value="">ทุกผล</option>
              <option value="true">สำเร็จ</option>
              <option value="false">ล้มเหลว</option>
            </Select>
          </>
        }
      />
      {list.error ? (
        <QueryError error={list.error} retry={() => void list.refetch()} />
      ) : !list.isPending && events.length === 0 ? (
        <Empty title="ไม่มีรายการ" />
      ) : (
        <ul className="divide-y divide-border">
          {events.map((e) => (
            <li key={e.id} className="flex flex-wrap items-center gap-3 px-4 py-2.5 text-[13px]">
              {e.ok ? <Badge tone="success">สำเร็จ</Badge> : <Badge tone="destructive">ล้มเหลว</Badge>}
              <span className="w-20 text-muted">{e.kind}</span>
              <span className="min-w-0 flex-1 truncate">
                {e.email ?? "ไม่ทราบบัญชี"}
                {e.detail ? <span className="text-muted"> · {e.detail}</span> : null}
              </span>
              <span className="text-muted">
                {e.clientKind === "admin-web" ? "Admin Web" : e.clientKind || "–"} · {platform(e.userAgent)}
              </span>
              <span className="w-28 text-right text-subtle" title={formatDateTime(e.createdAt)}>
                {formatRelative(e.createdAt)}
              </span>
            </li>
          ))}
        </ul>
      )}
      {list.hasNextPage ? (
        <div className="border-t border-border p-3 text-center">
          <Button size="sm" onClick={() => void list.fetchNextPage()} loading={list.isFetchingNextPage}>
            โหลดเพิ่ม
          </Button>
        </div>
      ) : null}
    </Panel>
  );
}

/* ---------- App integrity (anti-tamper) ---------- */

type TamperEvent = { id: string; installId: string | null; version: string | null; os: string | null; kind: string; ipHash: string | null; country: string | null; at: number };
type TamperKind = { kind: string; count: number; installs: number; last: number | null };

const OS_LABEL: Record<string, string> = { macos: "macOS", windows: "Windows", linux: "Linux" };

function kindLabel(kind: string): string {
  if (kind === "debugger") return "ดีบักเกอร์เกาะโปรแกรม";
  if (kind.startsWith("tool:")) return `เครื่องมือย้อนรอย: ${kind.slice(5)}`;
  return kind;
}

function AppIntegrityPanel() {
  const q = useQuery({ queryKey: ["admin", "integrity"], queryFn: () => api<{ events: TamperEvent[]; kinds: TamperKind[] }>("v1/admin/integrity") });
  return (
    <div className="grid gap-6">
      <Panel>
        <PanelHeader
          title="ความปลอดภัยของแอป"
          description="แอปเดสก์ท็อปรายงานเมื่อพบดีบักเกอร์เกาะโปรแกรมหรือเครื่องมือย้อนรอย ไม่มีภาพหน้าจอหรือไฟล์ของผู้ใช้ และ IP เก็บเป็น hash เท่านั้น"
          actions={
            <Button size="sm" variant="ghost" onClick={() => void q.refetch()} loading={q.isFetching}>
              <RefreshCw /> รีเฟรช
            </Button>
          }
        />
        {q.error ? (
          <QueryError error={q.error} retry={() => void q.refetch()} />
        ) : !q.data ? (
          <Skeleton className="m-4 h-32" />
        ) : q.data.kinds.length === 0 ? (
          <Empty title="ไม่มีเหตุการณ์">ยังไม่พบการพยายามดีบักหรือย้อนรอยโปรแกรมในช่วง 30 วันที่ผ่านมา</Empty>
        ) : (
          <div className="grid gap-3 p-4 sm:grid-cols-2 lg:grid-cols-3">
            {q.data.kinds.map((k) => (
              <div key={k.kind} className="rounded-[var(--radius-control)] border border-border p-3">
                <div className="flex items-center gap-2 text-[13px]">
                  <ShieldAlert className="size-4 text-destructive" />
                  <span className="min-w-0 truncate font-medium">{kindLabel(k.kind)}</span>
                </div>
                <div className="mt-2 flex items-baseline gap-2">
                  <span className="text-2xl font-semibold tabular-nums">{k.count}</span>
                  <span className="text-[12px] text-muted">ครั้ง · {k.installs} เครื่อง</span>
                </div>
                {k.last ? <div className="mt-1 text-[12px] text-subtle">ล่าสุด {formatRelative(k.last)}</div> : null}
              </div>
            ))}
          </div>
        )}
      </Panel>
      <Panel>
        <PanelHeader title="เหตุการณ์ล่าสุด" description="สูงสุด 500 รายการ" />
        {q.data && q.data.events.length > 0 ? (
          <div className="overflow-x-auto">
            <table className="w-full text-[13px]">
              <thead>
                <tr className="text-left text-[12px] text-muted">
                  <th className="px-4 py-2 font-medium">เวลา</th>
                  <th className="px-3 py-2 font-medium">ชนิด</th>
                  <th className="px-3 py-2 font-medium">การติดตั้ง</th>
                  <th className="px-3 py-2 font-medium">เวอร์ชัน</th>
                  <th className="px-3 py-2 font-medium">ระบบ</th>
                  <th className="px-3 py-2 font-medium">ประเทศ</th>
                  <th className="px-3 py-2 font-medium">IP (hash)</th>
                </tr>
              </thead>
              <tbody>
                {q.data.events.map((e) => (
                  <tr key={e.id} className="border-t border-border">
                    <td className="px-4 py-2.5 text-muted" title={formatDateTime(e.at)}>{formatRelative(e.at)}</td>
                    <td className="px-3 py-2.5">
                      <Badge tone={e.kind === "debugger" ? "destructive" : "warning"}>{kindLabel(e.kind)}</Badge>
                    </td>
                    <td className="px-3 py-2.5"><Mono>{e.installId ? e.installId.slice(0, 8) : "–"}</Mono></td>
                    <td className="px-3 py-2.5 text-muted">{e.version || "–"}</td>
                    <td className="px-3 py-2.5 text-muted">{(e.os && OS_LABEL[e.os]) || e.os || "–"}</td>
                    <td className="px-3 py-2.5 text-muted">{e.country || "–"}</td>
                    <td className="px-3 py-2.5"><Mono>{e.ipHash ? e.ipHash.slice(0, 10) : "–"}</Mono></td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        ) : q.data ? (
          <Empty title="ไม่มีเหตุการณ์" />
        ) : (
          <Skeleton className="m-4 h-24" />
        )}
      </Panel>
    </div>
  );
}

function SecurityPage() {
  const me = useMe();
  const url = useUrlState();
  const manage = can(me, "security.manage");
  const unlocked = canNow(me, "security.manage");
  const tabs = [{ value: "mfa", label: "MFA" }, { value: "sessions", label: "เซสชัน" }, { value: "integrity", label: "ความปลอดภัยแอป" }, ...(manage ? [{ value: "members", label: "ทีมงาน" }, { value: "events", label: "ประวัติการเข้าสู่ระบบ" }] : [])];
  const tab = tabs.some((t) => t.value === url.get("tab")) ? url.get("tab") : manage ? "members" : "mfa";
  const needsMfa = (tab === "members" || tab === "events") && !unlocked;

  return (
    <>
      <PageHeader title="Security Center" description="บทบาทของทีมงาน เซสชัน ประวัติการเข้าสู่ระบบ และ MFA" />
      <Tabs value={tab} onValueChange={(v) => url.set({ tab: v })}>
        <div className="mb-6 border-b border-border">
          <TabsList items={tabs} />
        </div>
      </Tabs>
      {needsMfa ? (
        <Panel>
          <Empty title="ต้องยืนยัน MFA ก่อน" action={<Button variant="primary" onClick={() => url.set({ tab: "mfa" })}><ShieldCheck /> ไปยืนยัน MFA</Button>}>
            ส่วนนี้แสดงข้อมูลความปลอดภัยของทุกบัญชี จึงต้องใช้เซสชันที่ยืนยัน MFA แล้ว
          </Empty>
        </Panel>
      ) : tab === "members" ? (
        <MembersPanel />
      ) : tab === "events" ? (
        <AuthEventsPanel />
      ) : tab === "sessions" ? (
        <SessionsPanel />
      ) : tab === "integrity" ? (
        <AppIntegrityPanel />
      ) : (
        <MfaPanel />
      )}
    </>
  );
}

export default function Page() {
  return (
    <Suspense>
      <SecurityPage />
    </Suspense>
  );
}
