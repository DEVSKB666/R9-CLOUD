"use client";

import { useInfiniteQuery, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { KeyRound, ShieldCheck, UserPlus, AlertTriangle, Camera, Monitor, Globe, Cpu, ChevronDown, ChevronUp } from "lucide-react";
import { Suspense, useEffect, useState } from "react";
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

/* ---------- Security Monitoring ---------- */

type MonitoringEvent = {
  id: string;
  userId: string | null;
  email: string;
  eventType: string;
  severity: string;
  details: Record<string, unknown>;
  machineId: string | null;
  ipAddress: string | null;
  createdAt: number;
  screenshots: { id: string; monitorIndex: number; fileSize: number; createdAt: number }[];
};

type MonitoringStats = {
  totalEvents: number;
  uniqueUsers: number;
  uniqueMachines: number;
  uniqueIps: number;
  criticalCount: number;
  highCount: number;
  debuggerCount: number;
  suspiciousProcessCount: number;
};

type MonitoringUser = {
  userId: string | null;
  email: string;
  eventCount: number;
  machineCount: number;
  ipCount: number;
  alertCount: number;
  firstSeen: number;
  lastSeen: number;
};

const severityTone = (s: string) => {
  switch (s) {
    case "Critical": return "destructive" as const;
    case "High": return "warning" as const;
    case "Medium": return "neutral" as const;
    default: return "neutral" as const;
  }
};

const eventLabel = (t: string) => {
  switch (t) {
    case "DebuggerDetected": return "ตรวจพบ Debugger";
    case "SuspiciousProcess": return "Process น่าสงสัย";
    case "TamperAttempt": return "ความพยายาม Tamper";
    case "MemoryScanDetected": return "ตรวจพบ Memory Scan";
    case "ApplicationStart": return "เปิดแอป";
    case "PeriodicCheck": return "ตรวจตามรอบ";
    case "ScreenshotCaptured": return "จับภาพหน้าจอ";
    default: return t;
  }
};

function ScreenshotViewer({ screenshotId }: { screenshotId: string }) {
  const [url, setUrl] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState(false);
  const [fullscreen, setFullscreen] = useState(false);

  useEffect(() => {
    let active = true;
    api<{ url: string }>(`v1/admin/security/screenshot/${screenshotId}`)
      .then((data) => { if (active) setUrl(data.url); })
      .catch(() => { if (active) setError(true); })
      .finally(() => { if (active) setLoading(false); });
    return () => { active = false; };
  }, [screenshotId]);

  if (loading) {
    return <Skeleton className="h-40 w-full" />;
  }
  if (error || !url) {
    return (
      <div className="flex h-20 items-center justify-center rounded-[var(--radius)] border border-border bg-surface text-[12px] text-muted">
        โหลดรูปไม่สำเร็จ
      </div>
    );
  }
  return (
    <>
      <button type="button" className="block" onClick={() => setFullscreen(true)}>
        <img src={url} alt="Security screenshot" className="max-h-48 rounded-[var(--radius)] border border-border transition hover:opacity-80" loading="lazy" />
      </button>
      {fullscreen ? (
        <Dialog open onOpenChange={() => setFullscreen(false)}>
          <DialogContent title="Screenshot" description="">
            <img src={url} alt="Security screenshot" className="w-full rounded-[var(--radius)]" />
          </DialogContent>
        </Dialog>
      ) : null}
    </>
  );
}

function MonitoringPanel() {
  const [view, setView] = useState<"events" | "users">("events");
  const [severity, setSeverity] = useState("");
  const [eventType, setEventType] = useState("");
  const [expandedEvent, setExpandedEvent] = useState<string | null>(null);

  const qs = new URLSearchParams({ limit: "50" });
  if (severity) qs.set("severity", severity);
  if (eventType) qs.set("event_type", eventType);

  const stats = useQuery({
    queryKey: ["security-monitoring", "stats"],
    queryFn: () => api<MonitoringStats>("v1/admin/security/stats"),
  });
  const events = useQuery({
    queryKey: ["security-monitoring", "events", qs.toString()],
    queryFn: () => api<{ events: MonitoringEvent[]; total: number }>(
      `v1/admin/security/events?${qs}`,
    ),
    enabled: view === "events",
  });
  const users = useQuery({
    queryKey: ["security-monitoring", "users"],
    queryFn: () => api<{ users: MonitoringUser[] }>("v1/admin/security/users"),
    enabled: view === "users",
  });

  return (
    <div className="grid gap-6">
      {/* Stats */}
      <div className="grid grid-cols-2 gap-4 sm:grid-cols-4">
        {[
          { label: "เหตุการณ์ทั้งหมด", value: stats.data?.totalEvents ?? "–", icon: Monitor },
          { label: "ผู้ใช้ไม่ซ้ำ", value: stats.data?.uniqueUsers ?? "–", icon: Globe },
          { label: "เครื่องไม่ซ้ำ", value: stats.data?.uniqueMachines ?? "–", icon: Cpu },
          { label: "แจ้งเตือนระดับสูง", value: (stats.data?.criticalCount ?? 0) + (stats.data?.highCount ?? 0) || "–", icon: AlertTriangle },
        ].map((s) => (
          <Panel key={s.label}>
            <div className="flex items-center justify-between p-4">
              <div>
                <div className="text-[12px] text-muted">{s.label}</div>
                <div className="mt-1 text-2xl font-semibold">{s.value}</div>
              </div>
              <s.icon className="h-8 w-8 text-muted" />
            </div>
          </Panel>
        ))}
      </div>

      {/* Detail stats */}
      {stats.data && (stats.data.debuggerCount > 0 || stats.data.suspiciousProcessCount > 0) ? (
        <Panel>
          <div className="flex flex-wrap gap-4 p-4 text-[13px]">
            {stats.data.debuggerCount > 0 ? (
              <div className="flex items-center gap-2">
                <Badge tone="destructive">Debugger</Badge>
                <span>{stats.data.debuggerCount} ครั้ง</span>
              </div>
            ) : null}
            {stats.data.suspiciousProcessCount > 0 ? (
              <div className="flex items-center gap-2">
                <Badge tone="warning">Process น่าสงสัย</Badge>
                <span>{stats.data.suspiciousProcessCount} ครั้ง</span>
              </div>
            ) : null}
          </div>
        </Panel>
      ) : null}

      {/* View toggle + filters */}
      <Panel>
        <PanelHeader
          title="เหตุการณ์ Security"
          actions={
            <div className="flex items-center gap-2">
              {view === "events" ? (
                <>
                  <Select aria-label="ระดับ" value={severity} onChange={(e) => setSeverity(e.target.value)} className="h-8 w-32">
                    <option value="">ทุกระดับ</option>
                    <option value="Critical">Critical</option>
                    <option value="High">High</option>
                    <option value="Medium">Medium</option>
                    <option value="Low">Low</option>
                  </Select>
                  <Select aria-label="ประเภท" value={eventType} onChange={(e) => setEventType(e.target.value)} className="h-8 w-44">
                    <option value="">ทุกประเภท</option>
                    <option value="DebuggerDetected">Debugger</option>
                    <option value="SuspiciousProcess">Process น่าสงสัย</option>
                    <option value="ApplicationStart">เปิดแอป</option>
                    <option value="PeriodicCheck">ตรวจตามรอบ</option>
                  </Select>
                </>
              ) : null}
              <Select aria-label="มุมมอง" value={view} onChange={(e) => setView(e.target.value as "events" | "users")} className="h-8 w-36">
                <option value="events">เหตุการณ์</option>
                <option value="users">รายผู้ใช้</option>
              </Select>
            </div>
          }
        />

        {view === "events" ? (
          events.error ? (
            <QueryError error={events.error} retry={() => void events.refetch()} />
          ) : !events.data ? (
            <Skeleton className="m-4 h-48" />
          ) : events.data.events.length === 0 ? (
            <Empty title="ยังไม่มีเหตุการณ์ security">
              เมื่อผู้ใช้เปิดแอป ระบบจะเริ่มส่งรายงานความปลอดภัยมาที่นี่โดยอัตโนมัติ
            </Empty>
          ) : (
            <ul className="divide-y divide-border">
              {events.data.events.map((e) => {
                const expanded = expandedEvent === e.id;
                return (
                  <li key={e.id} className="px-4 py-3">
                    <button type="button" className="flex w-full items-center gap-3 text-left text-[13px]" onClick={() => setExpandedEvent(expanded ? null : e.id)}>
                      <Badge tone={severityTone(e.severity)}>{e.severity}</Badge>
                      <span className="w-44 truncate font-medium">{eventLabel(e.eventType)}</span>
                      <span className="min-w-0 flex-1 truncate text-muted">{e.email || e.userId || "ไม่ทราบ"}</span>
                      {e.screenshots.length > 0 ? (
                        <span className="flex items-center gap-1 text-muted">
                          <Camera className="h-3.5 w-3.5" />
                          {e.screenshots.length}
                        </span>
                      ) : null}
                      <span className="w-28 text-right text-subtle" title={formatDateTime(e.createdAt)}>
                        {formatRelative(e.createdAt)}
                      </span>
                      {expanded ? <ChevronUp className="h-4 w-4 text-muted" /> : <ChevronDown className="h-4 w-4 text-muted" />}
                    </button>
                    {expanded ? (
                      <div className="mt-3 grid gap-2 rounded-[var(--radius)] border border-border bg-surface-secondary p-3 text-[12px]">
                        <div className="grid grid-cols-2 gap-2 sm:grid-cols-4">
                          <div><span className="text-muted">Machine ID:</span> <Mono>{e.machineId ? e.machineId.slice(0, 12) + "…" : "–"}</Mono></div>
                          <div><span className="text-muted">IP:</span> <Mono>{e.ipAddress ?? "–"}</Mono></div>
                          <div><span className="text-muted">OS:</span> {(e.details?.os as string) ?? "–"} / {(e.details?.arch as string) ?? ""}</div>
                          <div><span className="text-muted">Username:</span> {(e.details?.username as string) ?? "–"}</div>
                        </div>
                        {e.details?.details ? (
                          <pre className="mt-1 overflow-x-auto rounded bg-surface p-2 text-[11px]">
                            {JSON.stringify(e.details.details, null, 2)}
                          </pre>
                        ) : null}
                        {/* Screenshots section — แสดงเสมอ */}
                        <div className="mt-3 rounded-[var(--radius)] border border-border bg-surface p-3">
                          <div className="mb-2 flex items-center gap-2 text-[12px] font-medium">
                            <Camera className="h-4 w-4 text-muted" />
                            <span>ภาพหน้าจอ</span>
                            {e.screenshots.length > 0 ? (
                              <Badge tone="success">{e.screenshots.length} รูป</Badge>
                            ) : (
                              <Badge tone="neutral">ยังไม่มีรูป</Badge>
                            )}
                          </div>
                          {e.screenshots.length > 0 ? (
                            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3">
                              {e.screenshots.map((ss) => (
                                <div key={ss.id} className="overflow-hidden rounded-[var(--radius)] border border-border">
                                  <ScreenshotViewer screenshotId={ss.id} />
                                  <div className="bg-surface-secondary px-2 py-1 text-[11px] text-muted">
                                    จอ {ss.monitorIndex + 1} · {Math.round(ss.fileSize / 1024)} KB
                                  </div>
                                </div>
                              ))}
                            </div>
                          ) : (
                            <div className="flex h-24 items-center justify-center rounded-[var(--radius)] border border-dashed border-border text-[12px] text-muted">
                              <div className="text-center">
                                <Camera className="mx-auto mb-1 h-6 w-6 opacity-30" />
                                <div>รอ client อัปโหลด screenshot</div>
                                <div className="mt-0.5 text-[11px]">client ต้องเป็น v1.1.5+ และ sign-in อยู่</div>
                              </div>
                            </div>
                          )}
                        </div>
                      </div>
                    ) : null}
                  </li>
                );
              })}
            </ul>
          )
        ) : users.error ? (
          <QueryError error={users.error} retry={() => void users.refetch()} />
        ) : !users.data ? (
          <Skeleton className="m-4 h-48" />
        ) : users.data.users.length === 0 ? (
          <Empty title="ยังไม่มีข้อมูลผู้ใช้" />
        ) : (
          <div className="overflow-x-auto">
            <table className="w-full text-[13px]">
              <thead>
                <tr className="text-left text-[12px] text-muted">
                  <th className="px-4 py-2 font-medium">ผู้ใช้</th>
                  <th className="px-3 py-2 font-medium">เหตุการณ์</th>
                  <th className="px-3 py-2 font-medium">แจ้งเตือน</th>
                  <th className="px-3 py-2 font-medium">เครื่อง</th>
                  <th className="px-3 py-2 font-medium">IP</th>
                  <th className="px-3 py-2 font-medium">พบครั้งแรก</th>
                  <th className="px-3 py-2 font-medium">พบล่าสุด</th>
                </tr>
              </thead>
              <tbody>
                {users.data.users.map((u) => (
                  <tr key={u.userId ?? u.email} className="border-t border-border">
                    <td className="max-w-48 truncate px-4 py-2.5">{u.email || u.userId || "–"}</td>
                    <td className="px-3 py-2.5">{u.eventCount}</td>
                    <td className="px-3 py-2.5">
                      {u.alertCount > 0 ? <Badge tone="destructive">{u.alertCount}</Badge> : <span className="text-muted">0</span>}
                    </td>
                    <td className="px-3 py-2.5">{u.machineCount}</td>
                    <td className="px-3 py-2.5">{u.ipCount}</td>
                    <td className="px-3 py-2.5 text-muted">{formatRelative(u.firstSeen)}</td>
                    <td className="px-3 py-2.5 text-muted">{formatRelative(u.lastSeen)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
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
  const tabs = [{ value: "mfa", label: "MFA" }, { value: "sessions", label: "เซสชัน" }, ...(manage ? [{ value: "members", label: "ทีมงาน" }, { value: "events", label: "ประวัติการเข้าสู่ระบบ" }, { value: "monitoring", label: "การตรวจสอบ" }] : [])];
  const tab = tabs.some((t) => t.value === url.get("tab")) ? url.get("tab") : manage ? "members" : "mfa";
  const needsMfa = (tab === "members" || tab === "events" || tab === "monitoring") && !unlocked;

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
      ) : tab === "monitoring" ? (
        <MonitoringPanel />
      ) : tab === "sessions" ? (
        <SessionsPanel />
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
