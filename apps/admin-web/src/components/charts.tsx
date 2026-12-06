"use client";

import { Table2, LineChart as LineIcon } from "lucide-react";
import { useState } from "react";
import { Area, AreaChart, Bar, BarChart, CartesianGrid, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";
import { formatCompact, formatNumber } from "@/lib/format";
import { cn } from "@/lib/utils";
import { Button } from "./ui/button";

export interface Series {
  key: string;
  label: string;
  /** Fixed categorical slot (1–3), never derived from rank. */
  slot: 1 | 2 | 3;
}

const color = (slot: number) => `var(--series-${slot})`;

interface TipProps {
  active?: boolean;
  payload?: ReadonlyArray<{ dataKey?: unknown; value?: unknown }>;
  label?: unknown;
}

function ChartTooltip({ active, payload, label, series, formatX, formatY }: TipProps & { series: Series[]; formatX: (v: number) => string; formatY: (v: number) => string }) {
  if (!active || !payload?.length) return null;
  return (
    <div className="rounded-[var(--radius-control)] border border-border bg-surface px-3 py-2 text-[12px]">
      <p className="mb-1 text-muted">{formatX(Number(label))}</p>
      {series.map((s) => {
        const item = payload.find((p) => p.dataKey === s.key);
        return (
          <p key={s.key} className="flex items-center gap-2">
            <span className="size-2 rounded-full" style={{ background: color(s.slot) }} aria-hidden />
            <span className="text-muted">{s.label}</span>
            <span className="num ml-auto pl-3 font-medium text-fg">{item ? formatY(Number(item.value)) : "–"}</span>
          </p>
        );
      })}
    </div>
  );
}

function Legend({ series }: { series: Series[] }) {
  if (series.length < 2) return null;
  return (
    <ul className="flex flex-wrap gap-x-4 gap-y-1 text-[12px] text-muted">
      {series.map((s) => (
        <li key={s.key} className="flex items-center gap-1.5">
          <span className="h-0.5 w-3 rounded-full" style={{ background: color(s.slot) }} aria-hidden />
          {s.label}
        </li>
      ))}
    </ul>
  );
}

/**
 * Time series on one y-axis. Every chart has a table view, so values never
 * depend on reading colour or position alone.
 */
export type Point = Record<string, number | null>;

export function TimeChart({
  data,
  x,
  series,
  formatX,
  formatY = formatNumber,
  height = 220,
  kind = "area",
  title,
}: {
  data: Point[];
  x: string;
  series: Series[];
  formatX: (v: number) => string;
  formatY?: (v: number) => string;
  height?: number;
  kind?: "area" | "bar";
  title: string;
}) {
  const [table, setTable] = useState(false);
  return (
    <figure className="grid gap-3">
      <div className="flex items-center justify-between gap-3">
        <Legend series={series} />
        <Button variant="ghost" size="sm" className="ml-auto h-7 px-2 text-[12px]" onClick={() => setTable((v) => !v)} aria-pressed={table}>
          {table ? <LineIcon /> : <Table2 />}
          {table ? "กราฟ" : "ตาราง"}
        </Button>
      </div>
      {table ? (
        <div className="max-h-[260px] overflow-auto rounded-[var(--radius-control)] border border-border">
          <table className="w-full text-[13px]">
            <caption className="sr-only">{title}</caption>
            <thead className="sticky top-0 bg-surface">
              <tr>
                <th scope="col" className="border-b border-border px-3 py-2 text-left font-medium text-muted">
                  เวลา
                </th>
                {series.map((s) => (
                  <th key={s.key} scope="col" className="border-b border-border px-3 py-2 text-right font-medium text-muted">
                    {s.label}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {data.map((row) => (
                <tr key={String(row[x])}>
                  <td className="border-b border-border px-3 py-1.5">{formatX(Number(row[x]))}</td>
                  {series.map((s) => (
                    <td key={s.key} className="num border-b border-border px-3 py-1.5 text-right">
                      {row[s.key] === null || row[s.key] === undefined ? "–" : formatY(Number(row[s.key]))}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : (
        <div style={{ height }} role="img" aria-label={`${title} (เปิดมุมมองตารางเพื่ออ่านค่า)`}>
          <ResponsiveContainer width="100%" height="100%">
            {kind === "bar" ? (
              <BarChart data={data} margin={{ top: 4, right: 4, bottom: 0, left: 0 }} barCategoryGap="20%">
                <CartesianGrid vertical={false} stroke="var(--border)" />
                <XAxis dataKey={x} tickFormatter={formatX} tick={{ fill: "var(--subtle)", fontSize: 11 }} axisLine={false} tickLine={false} minTickGap={24} />
                <YAxis tickFormatter={formatCompact} tick={{ fill: "var(--subtle)", fontSize: 11 }} axisLine={false} tickLine={false} width={40} allowDecimals={false} />
                <Tooltip cursor={{ fill: "var(--surface-2)" }} content={(p) => <ChartTooltip {...p} series={series} formatX={formatX} formatY={formatY} />} />
                {series.map((s) => (
                  <Bar key={s.key} dataKey={s.key} stackId="a" fill={color(s.slot)} stroke="var(--surface)" strokeWidth={2} radius={[4, 4, 0, 0]} isAnimationActive={false} />
                ))}
              </BarChart>
            ) : (
              <AreaChart data={data} margin={{ top: 4, right: 4, bottom: 0, left: 0 }}>
                <CartesianGrid vertical={false} stroke="var(--border)" />
                <XAxis dataKey={x} tickFormatter={formatX} tick={{ fill: "var(--subtle)", fontSize: 11 }} axisLine={false} tickLine={false} minTickGap={24} />
                <YAxis tickFormatter={formatCompact} tick={{ fill: "var(--subtle)", fontSize: 11 }} axisLine={false} tickLine={false} width={40} allowDecimals={false} />
                <Tooltip cursor={{ stroke: "var(--border-strong)" }} content={(p) => <ChartTooltip {...p} series={series} formatX={formatX} formatY={formatY} />} />
                {series.map((s) => (
                  <Area
                    key={s.key}
                    type="monotone"
                    dataKey={s.key}
                    stroke={color(s.slot)}
                    strokeWidth={2}
                    fill={color(s.slot)}
                    fillOpacity={series.length === 1 ? 0.12 : 0.04}
                    dot={false}
                    activeDot={{ r: 4, stroke: "var(--surface)", strokeWidth: 2 }}
                    connectNulls={false}
                    isAnimationActive={false}
                  />
                ))}
              </AreaChart>
            )}
          </ResponsiveContainer>
        </div>
      )}
    </figure>
  );
}

/** Used-of-total meter for CPU, memory and disk. Unknown stays unknown. */
export function Meter({ label, used, total, format, warnAt = 0.8, critAt = 0.92 }: { label: string; used: number | null | undefined; total: number | null | undefined; format: (v: number) => string; warnAt?: number; critAt?: number }) {
  const known = used !== null && used !== undefined && total !== null && total !== undefined && total > 0;
  const ratio = known ? Math.min(1, used / total) : 0;
  const tone = !known ? "bg-border-strong" : ratio >= critAt ? "bg-destructive" : ratio >= warnAt ? "bg-warning" : "bg-primary";
  return (
    <div className="grid gap-1.5">
      <div className="flex items-baseline justify-between gap-2 text-[13px]">
        <span className="text-muted">{label}</span>
        <span className="num font-medium">{known ? `${Math.round(ratio * 100)}%` : "ไม่มีข้อมูล"}</span>
      </div>
      <div className="h-1.5 overflow-hidden rounded-full bg-surface-2" role="meter" aria-label={label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={known ? Math.round(ratio * 100) : undefined}>
        <div className={cn("h-full rounded-full", tone)} style={{ width: `${ratio * 100}%` }} />
      </div>
      <p className="num text-[12px] text-subtle">{known ? `${format(used)} จาก ${format(total)}` : "เซิร์ฟเวอร์ไม่ได้รายงานค่านี้"}</p>
    </div>
  );
}
