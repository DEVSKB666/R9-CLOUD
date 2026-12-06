"use client";

import { useQuery } from "@tanstack/react-query";
import { Download } from "lucide-react";
import { Suspense } from "react";
import { toast } from "sonner";
import { TimeChart } from "@/components/charts";
import { Empty, PageHeader, QueryError, Stat, StatRow, WidgetBoundary } from "@/components/page";
import { RangeSelect, useRange } from "@/components/range";
import { Button } from "@/components/ui/button";
import { Panel, PanelHeader, Skeleton } from "@/components/ui/panel";
import type { Analytics } from "@/features/types";
import { api, download } from "@/lib/api";
import { formatDate, formatDay, formatNumber } from "@/lib/format";
import { keys } from "@/lib/realtime/handlers";

const PLATFORM: Record<string, string> = { macos: "macOS", windows: "Windows", linux: "Linux", other: "อื่นๆ" };
const regions = typeof Intl.DisplayNames === "function" ? new Intl.DisplayNames(["th"], { type: "region" }) : null;

function Ranked({ title, rows, empty }: { title: string; rows: { id: string; name: string | null; streams: number; downloads: number }[]; empty: string }) {
  return (
    <Panel>
      <PanelHeader title={title} />
      {rows.length === 0 ? (
        <Empty title="ยังไม่มีข้อมูล">{empty}</Empty>
      ) : (
        <table className="w-full text-[13px]">
          <thead>
            <tr className="text-left text-[12px] text-muted">
              <th className="px-4 py-2 font-medium">ชื่อ</th>
              <th className="px-3 py-2 text-right font-medium">ฟัง</th>
              <th className="px-4 py-2 text-right font-medium">ดาวน์โหลด</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((r) => (
              <tr key={r.id} className="border-t border-border">
                <td className="max-w-0 truncate px-4 py-2">{r.name ?? <span className="text-muted">รายการที่ถูกลบ</span>}</td>
                <td className="num px-3 py-2 text-right">{formatNumber(r.streams)}</td>
                <td className="num px-4 py-2 text-right">{formatNumber(r.downloads)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </Panel>
  );
}

function Breakdown({ title, rows, label }: { title: string; rows: { key: string; users: number }[]; label: (k: string) => string }) {
  const max = Math.max(1, ...rows.map((r) => r.users));
  return (
    <Panel>
      <PanelHeader title={title} description="จำนวนผู้ใช้ที่ไม่ซ้ำกัน" />
      {rows.length === 0 ? (
        <Empty title="ยังไม่มีข้อมูล" />
      ) : (
        <ul className="grid gap-2.5 p-4">
          {rows.map((r) => (
            <li key={r.key} className="grid grid-cols-[120px_1fr_48px] items-center gap-3 text-[13px]">
              <span className="truncate">{label(r.key)}</span>
              <span className="h-2 overflow-hidden rounded-full bg-surface-2">
                <span className="block h-full rounded-full bg-[var(--series-1)]" style={{ width: `${(r.users / max) * 100}%` }} />
              </span>
              <span className="num text-right">{formatNumber(r.users)}</span>
            </li>
          ))}
        </ul>
      )}
    </Panel>
  );
}

function AnalyticsPage() {
  const { from, to, days } = useRange(30);
  const q = useQuery({ queryKey: [...keys.analytics, from, to], queryFn: () => api<Analytics>(`v1/admin/analytics?from=${from}&to=${to}`) });
  const d = q.data;
  const sum = (k: "streams" | "downloads" | "logins" | "newUsers") => d?.series.reduce((s, p) => s + p[k], 0);
  const series = (d?.series ?? []).map((p) => ({ date: p.date, activeUsers: p.activeUsers, streams: p.streams, downloads: p.downloads }));

  return (
    <>
      <PageHeader
        title="Analytics"
        description={d?.dataSince ? `นับจากเหตุการณ์จริงตั้งแต่ ${formatDate(d.dataSince)} ช่วงก่อนหน้านั้นไม่มีข้อมูลและไม่ถูกประมาณ` : "นับจากเหตุการณ์จริงเท่านั้น: การฟัง ดาวน์โหลด และการเข้าสู่ระบบจากแอป"}
        actions={
          <>
            <RangeSelect defaultDays={30} />
            <Button
              onClick={() =>
                download(`v1/admin/analytics/export.csv?from=${from}&to=${to}`, `r9cloud-analytics-${days}d.csv`).catch(() => toast.error("ส่งออกไม่สำเร็จ"))
              }
            >
              <Download /> ส่งออก CSV
            </Button>
          </>
        }
      />
      {q.error ? (
        <Panel>
          <QueryError error={q.error} retry={() => void q.refetch()} />
        </Panel>
      ) : (
        <div className="grid gap-6">
          <StatRow>
            <Stat label="ผู้ใช้รายเดือน (MAU)" value={formatNumber(d?.monthlyActiveUsers)} hint="30 วันล่าสุดของช่วงที่เลือก" loading={q.isPending} />
            <Stat label="การฟัง" value={formatNumber(sum("streams"))} loading={q.isPending} />
            <Stat label="ดาวน์โหลด" value={formatNumber(sum("downloads"))} loading={q.isPending} />
            <Stat label="ผู้ใช้ใหม่" value={formatNumber(sum("newUsers"))} hint={`เข้าสู่ระบบ ${formatNumber(sum("logins"))} ครั้ง`} loading={q.isPending} />
          </StatRow>
          <WidgetBoundary name="กราฟรายวัน">
            <div className="grid gap-6 xl:grid-cols-2">
              <Panel>
                <PanelHeader title="ผู้ใช้ที่ใช้งานรายวัน (DAU)" />
                <div className="p-4">{q.isPending ? <Skeleton className="h-[220px]" /> : <TimeChart title="ผู้ใช้ที่ใช้งานรายวัน" data={series} x="date" series={[{ key: "activeUsers", label: "ผู้ใช้", slot: 1 }]} formatX={formatDay} />}</div>
              </Panel>
              <Panel>
                <PanelHeader title="การฟังและดาวน์โหลดรายวัน" />
                <div className="p-4">
                  {q.isPending ? (
                    <Skeleton className="h-[220px]" />
                  ) : (
                    <TimeChart title="การฟังและดาวน์โหลดรายวัน" data={series} x="date" series={[{ key: "streams", label: "ฟัง", slot: 1 }, { key: "downloads", label: "ดาวน์โหลด", slot: 2 }]} formatX={formatDay} />
                  )}
                </div>
              </Panel>
            </div>
          </WidgetBoundary>
          <div className="grid gap-6 xl:grid-cols-2">
            <Ranked title="เสียงยอดนิยม" rows={d?.topSamples ?? []} empty="ยังไม่มีการฟังหรือดาวน์โหลดในช่วงนี้" />
            <Ranked title="แพ็กยอดนิยม" rows={d?.topPacks ?? []} empty="ยังไม่มีการฟังหรือดาวน์โหลดในช่วงนี้" />
            <Breakdown title="แพลตฟอร์ม" rows={d?.platforms ?? []} label={(k) => PLATFORM[k] ?? k} />
            <Breakdown title="ประเทศ (จาก Cloudflare)" rows={d?.countries ?? []} label={(k) => regions?.of(k) ?? k} />
          </div>
        </div>
      )}
    </>
  );
}

export default function Page() {
  return (
    <Suspense>
      <AnalyticsPage />
    </Suspense>
  );
}
