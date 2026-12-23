"use client";

import { useEffect, useState } from "react";
import { Area, AreaChart, ResponsiveContainer, YAxis } from "recharts";
import { TimeChart } from "@/components/charts";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { formatBytes, formatNumber } from "@/lib/format";
import { type LivePoint, useLiveMetrics } from "@/lib/realtime/live";

const clock = new Intl.DateTimeFormat("th-TH", { hour: "2-digit", minute: "2-digit", second: "2-digit" });

function LiveDot({ points }: { points: LivePoint[] }) {
  const last = points.at(-1);
  // The stream goes quiet when the server stops sending: mark it stale 10 s after the last point.
  const [staleAt, setStaleAt] = useState<number | null>(null);
  useEffect(() => {
    if (!last) return;
    const timer = setTimeout(() => setStaleAt(last.at), 10_000);
    return () => clearTimeout(timer);
  }, [last]);
  const fresh = !!last && staleAt !== last.at;
  return (
    <span className="inline-flex items-center gap-1.5 text-[12px] text-muted">
      <span className={fresh ? "size-2 animate-pulse rounded-full bg-success motion-reduce:animate-none" : "size-2 rounded-full bg-border-strong"} aria-hidden />
      {fresh ? "สด ทุก 3 วินาที" : "รอข้อมูลสด"}
    </span>
  );
}

/** Host and API metrics as they arrive over the realtime stream. */
export function LiveCharts() {
  const points = useLiveMetrics();
  const rows = points.map((p) => ({ ...p, rxKb: p.rx === null ? null : p.rx / 1024, txKb: p.tx === null ? null : p.tx / 1024 }));
  return (
    <Panel>
      <PanelHeader title="ข้อมูลสด" description="ค่าจากเซิร์ฟเวอร์ API ตั้งแต่เปิดหน้านี้ (สูงสุด 15 นาทีล่าสุด)" actions={<LiveDot points={points} />} />
      {points.length < 2 ? (
        <p className="p-4 text-[13px] text-muted">กำลังรอข้อมูลจากเซิร์ฟเวอร์ กราฟจะเริ่มวิ่งภายในไม่กี่วินาที</p>
      ) : (
        <div className="grid gap-6 p-4 lg:grid-cols-3">
          <TimeChart title="CPU และหน่วยความจำ (%)" data={rows} x="at" height={180} formatX={(v) => clock.format(v)} formatY={(v) => `${v.toFixed(1)}%`}
            series={[{ key: "cpu", label: "CPU", slot: 1 }, { key: "memory", label: "หน่วยความจำ", slot: 2 }]} />
          <TimeChart title="คำขอต่อนาที" data={rows} x="at" height={180} formatX={(v) => clock.format(v)} formatY={(v) => formatNumber(v)}
            series={[{ key: "rpm", label: "คำขอ/นาที", slot: 3 }]} />
          <TimeChart title="เครือข่าย (KB/s)" data={rows} x="at" height={180} formatX={(v) => clock.format(v)} formatY={(v) => `${formatBytes(v * 1024)}/s`}
            series={[{ key: "rxKb", label: "ขาเข้า", slot: 1 }, { key: "txKb", label: "ขาออก", slot: 2 }]} />
        </div>
      )}
    </Panel>
  );
}

/** A small moving line for a stat card. Decorative: the card shows the value. */
export function Sparkline({ field, height = 36 }: { field: keyof Omit<LivePoint, "at">; height?: number }) {
  const points = useLiveMetrics();
  if (points.length < 2) return <div style={{ height }} aria-hidden />;
  return (
    <div style={{ height }} aria-hidden>
      <ResponsiveContainer width="100%" height="100%">
        <AreaChart data={points} margin={{ top: 2, right: 0, bottom: 0, left: 0 }}>
          <YAxis hide domain={[0, "auto"]} />
          <Area type="monotone" dataKey={field} stroke="var(--series-1)" strokeWidth={1.5} fill="var(--series-1)" fillOpacity={0.12} dot={false} isAnimationActive={false} connectNulls />
        </AreaChart>
      </ResponsiveContainer>
    </div>
  );
}
