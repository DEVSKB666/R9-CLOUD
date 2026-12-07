"use client";

import { useQuery } from "@tanstack/react-query";
import { AlertTriangle, Download, Headphones, Library, Radio, UserCheck, UserPlus, Users } from "lucide-react";
import Link from "next/link";
import { Suspense } from "react";
import { BrandIcon, serviceBrand } from "@/components/brand-icon";
import { Meter } from "@/components/charts";
import { Empty, PageHeader, QueryError, Stat, StatRow, WidgetBoundary } from "@/components/page";
import { RangeSelect, useRange } from "@/components/range";
import { ServiceStatus, StatusBadge } from "@/components/ui/badge";
import { Panel, PanelHeader, Skeleton } from "@/components/ui/panel";
import type { Notification, Overview, SystemSnapshot } from "@/features/types";
import { api } from "@/lib/api";
import { formatBytes, formatDate, formatDuration, formatNumber, formatPercent, formatRelative } from "@/lib/format";
import { LiveCharts, Sparkline } from "@/features/monitoring/live-charts";
import { keys } from "@/lib/realtime/handlers";
import { useRealtime } from "@/providers/app-providers";

function Headline() {
  const { from, to, days } = useRange();
  const q = useQuery({ queryKey: [...keys.overview, from, to], queryFn: () => api<Overview>(`v1/admin/overview?from=${from}&to=${to}`), refetchInterval: 120_000 });
  const d = q.data;
  const p = (v?: { value: number; previous: number }) => (v ? { current: v.value, previous: v.previous } : undefined);
  if (q.error) return <Panel><QueryError error={q.error} retry={() => void q.refetch()} /></Panel>;
  return (
    <div className="grid gap-3">
      <StatRow>
        <Stat label="ผู้ใช้ทั้งหมด" icon={<Users />} value={formatNumber(d?.users.total)} hint={d ? `ใช้งานอยู่ ${formatNumber(d.users.active)} · ระงับ ${formatNumber(d.users.suspended)}` : undefined} loading={q.isPending} />
        <Stat label="ออนไลน์ตอนนี้" icon={<Radio />} value={formatNumber(d?.users.online)} hint={d ? `กำลังฟัง ${formatNumber(d.sessions.streaming)} คน` : undefined} loading={q.isPending} />
        <Stat label={`ผู้ใช้ใหม่ ${days} วัน`} icon={<UserPlus />} value={formatNumber(d?.users.new.value)} previous={p(d?.users.new)} loading={q.isPending} />
        <Stat label={`ผู้ใช้ที่ใช้งาน ${days} วัน`} icon={<UserCheck />} value={formatNumber(d?.users.activeInRange.value)} previous={p(d?.users.activeInRange)} loading={q.isPending} />
      </StatRow>
      <StatRow>
        <Stat label="การฟัง (stream)" icon={<Headphones />} value={formatNumber(d?.usage.streams.value)} previous={p(d?.usage.streams)} loading={q.isPending} />
        <Stat label="ดาวน์โหลด" icon={<Download />} value={formatNumber(d?.usage.downloads.value)} previous={p(d?.usage.downloads)} loading={q.isPending} />
        <Stat label="เสียงที่เผยแพร่" icon={<Library />} value={formatNumber(d?.catalog.publishedSamples)} hint={d ? `${formatNumber(d.catalog.publishedPacks)} แพ็ก · ${formatBytes(d.catalog.storedBytes)}` : undefined} loading={q.isPending} />
        <Stat
          label="งานล้มเหลว"
          icon={<AlertTriangle />}
          value={formatNumber(d?.jobs.failed)}
          tone={d && d.jobs.failed > 0 ? "destructive" : undefined}
          hint={d ? <Link href="/jobs?state=failed" className="hover:text-fg">ในคิว {formatNumber(d.jobs.queued)} งาน</Link> : undefined}
          loading={q.isPending}
        />
      </StatRow>
      {d ? (
        <p className="text-[12px] text-subtle">
          {d.usage.dataSince ? `สถิติการใช้งานเริ่มบันทึกตั้งแต่ ${formatDate(d.usage.dataSince)} ช่วงก่อนหน้านั้นไม่มีข้อมูล` : "ยังไม่มีสถิติการใช้งาน ระบบจะเริ่มนับเมื่อมีการฟัง ดาวน์โหลด หรือเข้าสู่ระบบครั้งแรก"}
        </p>
      ) : null}
    </div>
  );
}

function SystemPanel() {
  const q = useQuery({ queryKey: keys.system, queryFn: () => api<SystemSnapshot>("v1/admin/system"), refetchInterval: 30_000 });
  const live = useQuery<{ host: SystemSnapshot["host"]; api: SystemSnapshot["api"] }>({ queryKey: keys.metrics, queryFn: () => Promise.reject(new Error("live only")), enabled: false });
  const host = live.data?.host ?? q.data?.host ?? null;
  const apiStats = live.data?.api ?? q.data?.api;
  return (
    <Panel>
      <PanelHeader title="สถานะระบบ" description={q.data ? `ตรวจล่าสุด ${formatRelative(q.data.checkedAt)}` : undefined} actions={q.data ? <ServiceStatus status={q.data.status} /> : null} />
      {q.error ? (
        <QueryError error={q.error} retry={() => void q.refetch()} />
      ) : !q.data ? (
        <div className="grid gap-3 p-4">
          <Skeleton className="h-4 w-1/2" />
          <Skeleton className="h-4 w-2/3" />
        </div>
      ) : (
        <div className="grid gap-5 p-4">
          <ul className="grid gap-2">
            {[...q.data.checks.map((c) => ({ name: c.name, status: c.status, note: c.latencyMs !== null ? `${c.latencyMs} ms` : (c.note ?? "") })), ...q.data.services.map((s) => ({ name: s.name, status: s.status, note: s.ageMs !== null ? `heartbeat ${formatDuration(s.ageMs)} ที่แล้ว` : (s.note ?? "") }))].map((row) => (
              <li key={row.name} className="flex items-center justify-between gap-3 text-[13px]">
                <span className="flex min-w-0 items-center gap-2 truncate">
                  {serviceBrand(row.name) ? <BrandIcon brand={serviceBrand(row.name)!} /> : <span className="size-4 shrink-0" aria-hidden />}
                  <span className="truncate">
                    {row.name} <span className="text-subtle">{row.note}</span>
                  </span>
                </span>
                <ServiceStatus status={row.status} />
              </li>
            ))}
          </ul>
          <div className="grid gap-4 sm:grid-cols-2">
            <div className="grid gap-2">
              <Meter label="CPU" used={host?.cpuPercent ?? null} total={host?.cpuPercent === null || !host ? null : 100} format={(v) => `${Math.round(v)}%`} />
              <Sparkline field="cpu" />
            </div>
            <div className="grid gap-2">
              <Meter label="หน่วยความจำ" used={host?.memory?.usedBytes} total={host?.memory?.totalBytes} format={formatBytes} />
              <Sparkline field="memory" />
            </div>
          </div>
          <dl className="grid grid-cols-3 gap-3 border-t border-border pt-4 text-[13px]">
            <div>
              <dt className="text-muted">คำขอ/นาที</dt>
              <dd className="num font-medium">{formatNumber(apiStats?.requestsPerMinute)}</dd>
            </div>
            <div>
              <dt className="text-muted">p95</dt>
              <dd className="num font-medium">{apiStats?.p95Ms === null || apiStats?.p95Ms === undefined ? "–" : `${apiStats.p95Ms} ms`}</dd>
            </div>
            <div>
              <dt className="text-muted">อัตรา error</dt>
              <dd className="num font-medium">{formatPercent(apiStats?.errorRate)}</dd>
            </div>
          </dl>
        </div>
      )}
    </Panel>
  );
}

const SEVERITY = { info: "neutral", warning: "warning", critical: "destructive" } as const;

function RecentAlerts() {
  const q = useQuery({ queryKey: [...keys.notifications, "recent"], queryFn: () => api<{ notifications: Notification[] }>("v1/admin/notifications?limit=6") });
  return (
    <Panel>
      <PanelHeader title="การแจ้งเตือนล่าสุด" actions={<Link href="/notifications" className="text-[13px] text-primary hover:underline">ดูทั้งหมด</Link>} />
      {q.error ? (
        <QueryError error={q.error} retry={() => void q.refetch()} />
      ) : q.data && q.data.notifications.length === 0 ? (
        <Empty title="ไม่มีการแจ้งเตือน">เมื่องานล้มเหลว บริการหยุด หรือ backup ไม่สำเร็จ จะแสดงที่นี่</Empty>
      ) : (
        <ul className="divide-y divide-border">
          {(q.data?.notifications ?? []).map((n) => (
            <li key={n.id} className="flex items-start gap-3 px-4 py-3">
              <StatusBadge tone={SEVERITY[n.severity]} label={n.severity === "critical" ? "วิกฤต" : n.severity === "warning" ? "เตือน" : "ข้อมูล"} />
              <div className="min-w-0 flex-1">
                <p className="truncate text-[13px] font-medium">{n.title}</p>
                {n.body ? <p className="truncate text-[12px] text-muted">{n.body}</p> : null}
              </div>
              <span className="text-[12px] whitespace-nowrap text-subtle">{formatRelative(n.createdAt)}</span>
            </li>
          ))}
        </ul>
      )}
    </Panel>
  );
}

function OverviewPage() {
  const { status } = useRealtime();
  return (
    <>
      <PageHeader title="Overview" description={status === "live" ? "ตัวเลขอัปเดตตามเหตุการณ์จริงจากเซิร์ฟเวอร์" : "ตัวเลขจากเซิร์ฟเวอร์ (realtime ไม่ได้เชื่อมต่ออยู่ ระบบดึงข้อมูลใหม่เป็นระยะ)"} actions={<RangeSelect />} />
      <div className="grid gap-6">
        <WidgetBoundary name="ตัวเลขหลัก">
          <Headline />
        </WidgetBoundary>
        <div className="grid gap-6 xl:grid-cols-2">
          <WidgetBoundary name="สถานะระบบ">
            <SystemPanel />
          </WidgetBoundary>
          <WidgetBoundary name="การแจ้งเตือน">
            <RecentAlerts />
          </WidgetBoundary>
        </div>
        <WidgetBoundary name="ข้อมูลสด">
          <LiveCharts />
        </WidgetBoundary>
      </div>
    </>
  );
}

export default function Page() {
  return (
    <Suspense>
      <OverviewPage />
    </Suspense>
  );
}
