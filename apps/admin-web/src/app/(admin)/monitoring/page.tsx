"use client";

import { useQuery } from "@tanstack/react-query";
import { BrandIcon, serviceBrand } from "@/components/brand-icon";
import { Meter, TimeChart } from "@/components/charts";
import { LiveCharts } from "@/features/monitoring/live-charts";
import { Mono, PageHeader, QueryError, Stat, StatRow, WidgetBoundary } from "@/components/page";
import { ServiceStatus } from "@/components/ui/badge";
import { Select } from "@/components/ui/field";
import { Panel, PanelHeader, Skeleton } from "@/components/ui/panel";
import type { MetricPoint, SystemSnapshot } from "@/features/types";
import { api } from "@/lib/api";
import { formatBytes, formatDateTime, formatDuration, formatNumber, formatPercent, formatRelative } from "@/lib/format";
import { keys } from "@/lib/realtime/handlers";
import { useState } from "react";

const time = new Intl.DateTimeFormat("th-TH", { hour: "2-digit", minute: "2-digit" });

export default function MonitoringPage() {
  const system = useQuery({ queryKey: keys.system, queryFn: () => api<SystemSnapshot>("v1/admin/system"), refetchInterval: 15_000 });
  const live = useQuery<{ host: SystemSnapshot["host"]; api: SystemSnapshot["api"] }>({ queryKey: keys.metrics, queryFn: () => Promise.reject(new Error("live only")), enabled: false });
  const [minutes, setMinutes] = useState(60);
  const history = useQuery({ queryKey: [...keys.metrics, "history", minutes], queryFn: () => api<{ points: MetricPoint[] }>(`v1/admin/metrics/history?minutes=${minutes}`), refetchInterval: 60_000 });

  const s = system.data;
  const host = live.data?.host ?? s?.host ?? null;
  const apiStats = live.data?.api ?? s?.api;
  const points = (history.data?.points ?? []).map((p) => ({ at: p.at, requests: p.requests, errors: p.errors, p95: p.p95Ms }));

  return (
    <>
      <PageHeader
        title="Monitoring"
        description={s ? `สถานะจาก heartbeat ของแต่ละบริการ: ไม่มี heartbeat เกิน ${formatDuration(s.thresholds.staleMs)} ถือว่าไม่ทราบสถานะ เกิน ${formatDuration(s.thresholds.offlineMs)} ถือว่าออฟไลน์` : undefined}
        actions={s ? <ServiceStatus status={s.status} /> : null}
      />
      {system.error ? (
        <Panel>
          <QueryError error={system.error} retry={() => void system.refetch()} />
        </Panel>
      ) : (
        <div className="grid gap-6">
          <StatRow>
            <Stat label="คำขอต่อนาที" value={formatNumber(apiStats?.requestsPerMinute)} loading={!apiStats} hint={apiStats ? `เฉลี่ย ${apiStats.windowMinutes} นาทีล่าสุด` : undefined} />
            <Stat label="Latency p50" value={apiStats?.p50Ms === null || apiStats?.p50Ms === undefined ? "–" : `${apiStats.p50Ms} ms`} loading={!apiStats} />
            <Stat label="Latency p95" value={apiStats?.p95Ms === null || apiStats?.p95Ms === undefined ? "–" : `${apiStats.p95Ms} ms`} loading={!apiStats} tone={apiStats?.p95Ms && apiStats.p95Ms > 1500 ? "warning" : undefined} />
            <Stat label="อัตรา error (5xx)" value={formatPercent(apiStats?.errorRate)} loading={!apiStats} tone={apiStats?.errorRate && apiStats.errorRate > 0.02 ? "destructive" : undefined} />
          </StatRow>

          <WidgetBoundary name="ข้อมูลสด">
            <LiveCharts />
          </WidgetBoundary>

          <div className="grid gap-6 xl:grid-cols-[1fr_380px]">
            <WidgetBoundary name="บริการ">
              <Panel>
                <PanelHeader title="บริการและ worker" description={s ? `ตรวจล่าสุด ${formatRelative(s.checkedAt)}` : undefined} />
                {!s ? (
                  <div className="p-4">
                    <Skeleton className="h-24" />
                  </div>
                ) : (
                  <div className="overflow-x-auto">
                    <table className="w-full text-[13px]">
                      <thead>
                        <tr className="text-left text-[12px] text-muted">
                          <th className="px-4 py-2 font-medium">บริการ</th>
                          <th className="px-3 py-2 font-medium">สถานะ</th>
                          <th className="px-3 py-2 font-medium">Heartbeat ล่าสุด</th>
                          <th className="px-3 py-2 font-medium">เริ่มทำงาน</th>
                          <th className="px-4 py-2 font-medium">เวอร์ชัน</th>
                        </tr>
                      </thead>
                      <tbody>
                        {s.checks.map((c) => (
                          <tr key={c.name} className="border-t border-border">
                            <td className="px-4 py-2.5"><span className="flex items-center gap-2">{serviceBrand(c.name) ? <BrandIcon brand={serviceBrand(c.name)!} /> : null}{c.name === "database" ? "Database (PostgreSQL)" : c.name === "media" ? "Media server" : c.name}</span></td>
                            <td className="px-3 py-2.5">
                              <ServiceStatus status={c.status} />
                            </td>
                            <td className="px-3 py-2.5 text-muted" colSpan={3}>
                              {c.latencyMs !== null ? `ตอบใน ${c.latencyMs} ms` : (c.note ?? "–")}
                            </td>
                          </tr>
                        ))}
                        {s.services.map((svc) => (
                          <tr key={svc.name} className="border-t border-border">
                            <td className="px-4 py-2.5"><span className="flex items-center gap-2">{serviceBrand(svc.name) ? <BrandIcon brand={serviceBrand(svc.name)!} /> : null}{svc.name}</span></td>
                            <td className="px-3 py-2.5">
                              <ServiceStatus status={svc.status} />
                            </td>
                            <td className="px-3 py-2.5 text-muted">{svc.lastBeat ? formatRelative(svc.lastBeat) : (svc.note ?? "ยังไม่เคยรายงาน")}</td>
                            <td className="px-3 py-2.5 text-muted">{svc.startedAt ? formatDateTime(svc.startedAt) : "–"}</td>
                            <td className="px-4 py-2.5">
                              <Mono>{svc.gitSha ? svc.gitSha.slice(0, 8) : "–"}</Mono>
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                )}
              </Panel>
            </WidgetBoundary>

            <WidgetBoundary name="เซิร์ฟเวอร์">
              <Panel>
                <PanelHeader title="เซิร์ฟเวอร์ API" description={host ? `ข้อมูลเมื่อ ${formatRelative(host.sampledAt)}` : "เซิร์ฟเวอร์ไม่ได้รายงานค่า (ไม่ได้รันบน Linux)"} />
                <div className="grid gap-5 p-4">
                  <Meter label={`CPU${host ? ` (${host.cpus} cores)` : ""}`} used={host?.cpuPercent ?? null} total={host && host.cpuPercent !== null ? 100 : null} format={(v) => `${Math.round(v)}%`} />
                  <Meter label="หน่วยความจำ" used={host?.memory?.usedBytes} total={host?.memory?.totalBytes} format={formatBytes} />
                  <Meter label="ดิสก์ข้อมูล" used={host?.disk?.usedBytes} total={host?.disk?.totalBytes} format={formatBytes} warnAt={0.8} critAt={0.9} />
                  <dl className="grid grid-cols-2 gap-3 border-t border-border pt-4 text-[13px]">
                    <div>
                      <dt className="text-muted">เครือข่ายขาเข้า</dt>
                      <dd className="num font-medium">{host?.network.rxBytesPerSec != null ? `${formatBytes(host.network.rxBytesPerSec)}/s` : "–"}</dd>
                    </div>
                    <div>
                      <dt className="text-muted">เครือข่ายขาออก</dt>
                      <dd className="num font-medium">{host?.network.txBytesPerSec != null ? `${formatBytes(host.network.txBytesPerSec)}/s` : "–"}</dd>
                    </div>
                    <div>
                      <dt className="text-muted">Load (1/5/15 นาที)</dt>
                      <dd className="num font-medium">{host?.load?.length ? host.load.map((l) => l.toFixed(2)).join(" / ") : "–"}</dd>
                    </div>
                    <div>
                      <dt className="text-muted">Uptime</dt>
                      <dd className="num font-medium">{host?.uptimeSec ? formatDuration(host.uptimeSec * 1000) : "–"}</dd>
                    </div>
                  </dl>
                </div>
              </Panel>
            </WidgetBoundary>
          </div>

          <WidgetBoundary name="กราฟคำขอ">
            <Panel>
              <PanelHeader
                title="คำขอและ error ต่อนาที"
                actions={
                  <Select aria-label="ช่วงเวลา" value={String(minutes)} onChange={(e) => setMinutes(Number(e.target.value))} className="w-32">
                    <option value="60">1 ชั่วโมง</option>
                    <option value="360">6 ชั่วโมง</option>
                    <option value="1440">24 ชั่วโมง</option>
                    <option value="10080">7 วัน</option>
                  </Select>
                }
              />
              <div className="grid gap-6 p-4 lg:grid-cols-2">
                {history.error ? (
                  <QueryError error={history.error} retry={() => void history.refetch()} />
                ) : points.length === 0 && !history.isPending ? (
                  <p className="text-[13px] text-muted lg:col-span-2">ยังไม่มีข้อมูลสรุปรายนาที ระบบเริ่มเก็บหลัง API ทำงานครบ 1 นาที</p>
                ) : (
                  <>
                    <TimeChart title="คำขอและ error ต่อนาที" data={points} x="at" series={[{ key: "requests", label: "คำขอ", slot: 1 }, { key: "errors", label: "5xx", slot: 2 }]} formatX={(v) => time.format(v)} />
                    <TimeChart title="Latency p95 ต่อนาที" data={points} x="at" series={[{ key: "p95", label: "p95 (ms)", slot: 3 }]} formatX={(v) => time.format(v)} formatY={(v) => `${formatNumber(v)} ms`} />
                  </>
                )}
              </div>
            </Panel>
          </WidgetBoundary>
        </div>
      )}
    </>
  );
}
