"use client";

import { useQuery } from "@tanstack/react-query";
import { AlertTriangle, Container, Globe2, HardDrive, Headphones, MemoryStick, Network } from "lucide-react";
import { Suspense, useEffect, useMemo } from "react";
import { BrandIcon } from "@/components/brand-icon";
import { TimeChart } from "@/components/charts";
import { PageHeader, QueryError, Stat, StatRow } from "@/components/page";
import { useUrlState } from "@/components/range";
import { Badge, StatusBadge } from "@/components/ui/badge";
import { Tabs, TabsContent, TabsList } from "@/components/ui/overlay";
import { Panel, PanelHeader, Skeleton } from "@/components/ui/panel";
import { ContainerCard, HostServices, stateOf } from "@/features/server/containers";
import { Topology } from "@/features/server/topology";
import { SettingsLink } from "@/features/settings/parts";
import type { Notification } from "@/features/types";
import { api } from "@/lib/api";
import { formatBytes, formatNumber, formatPercent, formatRelative } from "@/lib/format";
import { useLiveMetrics } from "@/lib/realtime/live";
import { pushServer, type ServerPayload, useServerLive } from "@/lib/realtime/server-live";
import { useNow } from "@/lib/use-now";
import { useMe } from "@/providers/app-providers";

interface CloudflareRow {
  name: string | number;
  requests: number;
  bytes: number;
}

interface Overview extends ServerPayload {
  cloudflare: {
    configured: boolean;
    error: string;
    at: number;
    data: {
      requests: number;
      bytes: number;
      cacheHit: number;
      errors5xx: number;
      cache: CloudflareRow[];
      status: CloudflareRow[];
      countries: CloudflareRow[];
      hosts: CloudflareRow[];
      series: { t: string; requests: number; bytes: number }[];
    } | null;
  };
  rules: { critical: string[]; noStop: string[] };
}

const clock = new Intl.DateTimeFormat("th-TH", { hour: "2-digit", minute: "2-digit", second: "2-digit" });
const minute = new Intl.DateTimeFormat("th-TH", { hour: "2-digit", minute: "2-digit" });
const rate = (v: number) => `${formatBytes(Math.max(0, v))}/s`;

function LiveTag({ at }: { at: number | undefined }) {
  const now = useNow();
  // Before the clock starts, trust a snapshot that just arrived.
  const fresh = !!at && (now === 0 || now - at < 20_000);
  return (
    <span className="inline-flex items-center gap-1.5 text-[12px] text-muted">
      <span className={fresh ? "live-dot size-2 rounded-full bg-success" : "size-2 rounded-full bg-border-strong"} aria-hidden />
      {fresh ? "สด ทุก 5 วินาที" : "รอข้อมูลสด"}
    </span>
  );
}

function AgentMissing({ error }: { error: string }) {
  return (
    <Panel className="mb-6 border-warning/40">
      <div className="flex items-start gap-3 p-4">
        <AlertTriangle className="mt-0.5 size-5 shrink-0 text-warning" />
        <div>
          <h2 className="text-[15px] font-semibold">ยังอ่านข้อมูล Docker ไม่ได้</h2>
          <p className="text-[13px] text-muted">
            ตัวกลางควบคุม Docker (container agent) ยังไม่ทำงานหรือยังไม่ได้ติดตั้งบนเซิร์ฟเวอร์ ข้อมูลเครื่องและ CDN ยังแสดงได้ตามปกติ
          </p>
          {error ? <p className="num mt-1 text-[12px] text-muted">{error}</p> : null}
        </div>
      </div>
    </Panel>
  );
}

function Cloudflare({ cf }: { cf: Overview["cloudflare"] | undefined }) {
  if (!cf?.configured) {
    return (
      <Panel>
        <div className="flex items-start gap-3 p-4">
          <BrandIcon brand="cloudflare" size={28} />
          <div>
            <h3 className="text-[15px] font-semibold">Cloudflare Analytics</h3>
            <p className="text-[13px] text-muted">
              ใส่ API token แบบอ่านอย่างเดียว (Analytics: Read) และ Zone ID เพื่อดู cache hit, bandwidth, ประเทศ และ error ที่ขอบ CDN{" "}
              <SettingsLink section="connections">ตั้งค่าใน Settings → การเชื่อมต่อ</SettingsLink>
            </p>
          </div>
        </div>
      </Panel>
    );
  }
  const d = cf.data;
  const series = (d?.series ?? []).map((p) => ({ at: Date.parse(p.t), requests: p.requests, mb: p.bytes / 1_048_576 }));
  return (
    <Panel>
      <PanelHeader
        title={
          <span className="inline-flex items-center gap-2">
            <BrandIcon brand="cloudflare" size={18} /> Cloudflare ชั่วโมงล่าสุด
          </span>
        }
        description={cf.error ? `ดึงข้อมูลไม่สำเร็จ: ${cf.error}` : cf.at ? `อัปเดต ${formatRelative(cf.at)} (ทุก 1 นาที)` : "กำลังดึงข้อมูลครั้งแรก"}
      />
      {d ? (
        <div className="grid gap-6 p-4">
          <StatRow className="lg:grid-cols-4">
            <Stat label="คำขอ" value={formatNumber(d.requests)} />
            <Stat label="ส่งออกจาก CDN" value={formatBytes(d.bytes)} />
            <Stat label="Cache hit" value={formatPercent(d.cacheHit)} tone={d.cacheHit < 0.5 && d.requests > 100 ? "warning" : undefined} />
            <Stat label="Error 5xx" value={formatNumber(d.errors5xx)} tone={d.errors5xx > 0 ? "destructive" : undefined} />
          </StatRow>
          {series.length > 1 ? (
            <TimeChart title="คำขอและข้อมูลต่อนาที" data={series} x="at" height={190} formatX={(v) => minute.format(v)} formatY={(v) => formatNumber(v)}
              series={[{ key: "requests", label: "คำขอ", slot: 1 }, { key: "mb", label: "MB", slot: 3 }]} />
          ) : null}
          <div className="grid gap-6 md:grid-cols-3">
            {([["ประเทศ", d.countries], ["โดเมน", d.hosts], ["สถานะ cache", d.cache]] as const).map(([title, rows]) => (
              <div key={title}>
                <h4 className="mb-2 text-[13px] font-medium">{title}</h4>
                <ul className="grid gap-1.5">
                  {rows.slice(0, 6).map((r) => (
                    <li key={String(r.name)} className="flex items-center justify-between gap-2 text-[12.5px]">
                      <span className="truncate">{String(r.name || "—")}</span>
                      <span className="num text-muted">{formatNumber(r.requests)}</span>
                    </li>
                  ))}
                </ul>
              </div>
            ))}
          </div>
        </div>
      ) : (
        <p className="p-4 text-[13px] text-muted">{cf.error ? "ตรวจสอบ token และ Zone ID ใน Settings" : "กำลังโหลด"}</p>
      )}
    </Panel>
  );
}

function Alerts() {
  const list = useQuery({ queryKey: ["notifications", "server"], queryFn: () => api<{ notifications: Notification[] }>("v1/admin/notifications?limit=200"), refetchInterval: 30_000 });
  const items = (list.data?.notifications ?? []).filter((n) => n.kind === "server" || n.kind === "service");
  if (list.error) return <QueryError error={list.error} retry={() => list.refetch()} />;
  return (
    <Panel>
      <PanelHeader title="แจ้งเตือนของเซิร์ฟเวอร์" description="container หยุด/รีสตาร์ตเอง, แรมหรือ CPU เกิน 90% นาน 5 นาที, OOM, health check ไม่ผ่าน และคำสั่งของ Owner ส่งไป Discord ด้วยเมื่อเปิดไว้" />
      {items.length === 0 ? (
        <p className="p-6 text-center text-[13px] text-muted">ยังไม่มีปัญหา ระบบจะแจ้งที่นี่และในกระดิ่งทันทีที่พบ</p>
      ) : (
        <ul className="divide-y divide-border">
          {items.slice(0, 60).map((n) => (
            <li key={n.id} className="flex items-start gap-3 px-4 py-3">
              <StatusBadge tone={n.severity === "critical" ? "destructive" : n.severity === "warning" ? "warning" : "neutral"} label={n.severity === "critical" ? "วิกฤต" : n.severity === "warning" ? "เตือน" : "ข้อมูล"} />
              <div className="min-w-0 flex-1">
                <p className="text-[13px] font-medium">{n.title}</p>
                <p className="text-[12.5px] text-muted">{n.body}</p>
              </div>
              <span className="num shrink-0 text-[12px] text-muted">{formatRelative(n.createdAt)}</span>
            </li>
          ))}
        </ul>
      )}
    </Panel>
  );
}

function ServerPage() {
  const me = useMe();
  const url = useUrlState();
  const tab = url.get("tab") || "containers";
  const scope = url.get("scope") || "r9";
  const overview = useQuery({ queryKey: ["server"], queryFn: () => api<Overview>("v1/admin/server"), refetchInterval: 60_000 });
  const live = useServerLive();
  const metrics = useLiveMetrics();

  // Seed the live store so the page has data before the first push arrives.
  useEffect(() => {
    if (overview.data && !live.latest) pushServer(overview.data);
  }, [overview.data, live.latest]);

  const data: ServerPayload | null = live.latest ?? overview.data ?? null;
  const containers = useMemo(() => data?.snapshot?.containers ?? [], [data]);
  const shown = useMemo(() => {
    const own = (c: (typeof containers)[number]) => c.project === "samplevault-owner";
    return containers
      .filter((c) => (scope === "all" ? true : scope === "r9" ? own(c) : !own(c)))
      .sort((a, b) => Number(b.critical) - Number(a.critical) || Number(b.state === "running") - Number(a.state === "running") || a.short.localeCompare(b.short));
  }, [containers, scope]);
  const running = containers.filter((c) => c.state === "running").length;
  const problems = containers.filter((c) => stateOf(c).tone === "destructive").length;
  const host = data?.host;
  const control = me?.role === "owner";
  const noStop = overview.data?.rules.noStop ?? ["api", "tunnel", "agent"];
  const cdnRows = live.cdn.map((p) => ({ at: p.at, edge: p.edgeOut / 1024, media: p.mediaOut / 1024, api: p.apiOut / 1024 }));
  const netRows = metrics.map((p) => ({ at: p.at, rx: p.rx === null ? null : p.rx / 1024, tx: p.tx === null ? null : p.tx / 1024 }));

  return (
    <>
      <PageHeader
        title="Server"
        description="ทุกอย่างบนเครื่อง VPS: container ของ Docker, บริการบนเครื่อง, เครือข่าย และ CDN แบบสด สั่งเปิด ปิด หรือรีสตาร์ตได้เฉพาะ Owner ที่ยืนยันตัวตนสองขั้น"
        actions={<LiveTag at={data?.snapshot?.at} />}
      />
      {overview.error && !data ? <QueryError error={overview.error} retry={() => overview.refetch()} /> : null}
      {data && !data.agent.connected ? <AgentMissing error={data.agent.error} /> : null}

      <StatRow className="mb-6 lg:grid-cols-6">
        <Stat label="CPU เครื่อง" icon={<MemoryStick className="size-4" />} value={host?.cpuPercent != null ? `${host.cpuPercent.toFixed(0)}%` : "—"} hint={host?.load ? `load ${host.load.map((l) => l.toFixed(2)).join(" ")}` : undefined} loading={!data} />
        <Stat label="แรม" icon={<MemoryStick className="size-4" />} value={host?.memory ? formatPercent(host.memory.usedBytes / host.memory.totalBytes) : "—"} hint={host?.memory ? `${formatBytes(host.memory.usedBytes)} / ${formatBytes(host.memory.totalBytes)}` : undefined} tone={host?.memory && host.memory.usedBytes / host.memory.totalBytes > 0.9 ? "warning" : undefined} loading={!data} />
        <Stat label="ดิสก์" icon={<HardDrive className="size-4" />} value={host?.disk ? formatPercent(host.disk.usedBytes / host.disk.totalBytes) : "—"} hint={host?.disk ? `ว่าง ${formatBytes(host.disk.totalBytes - host.disk.usedBytes)}` : undefined} tone={host?.disk && host.disk.usedBytes / host.disk.totalBytes > 0.85 ? "warning" : undefined} loading={!data} />
        <Stat label="เครือข่าย" icon={<Network className="size-4" />} value={host ? rate((host.network.rxBytesPerSec ?? 0) + (host.network.txBytesPerSec ?? 0)) : "—"} hint={host ? `เข้า ${rate(host.network.rxBytesPerSec ?? 0)} · ออก ${rate(host.network.txBytesPerSec ?? 0)}` : undefined} loading={!data} />
        <Stat label="Containers" icon={<Container className="size-4" />} value={`${running}/${containers.length}`} hint={problems > 0 ? `มีปัญหา ${problems}` : "ทำงานปกติ"} tone={problems > 0 ? "destructive" : undefined} loading={!data} />
        <Stat label="คนใช้งานอยู่" icon={<Headphones className="size-4" />} value={formatNumber(data?.cdn.listeners ?? 0)} hint={`CDN ส่ง ${rate(data?.cdn.edgeOut ?? 0)}`} loading={!data} />
      </StatRow>

      <Panel className="mb-6">
        <PanelHeader title="เส้นทางข้อมูล" description="จากแอปผู้ใช้ผ่าน Cloudflare เข้าเครื่อง แล้วไปถึงแต่ละบริการ จุดที่วิ่งเร็วขึ้นแปลว่ามีข้อมูลไหลมากขึ้น สีบอกสถานะของปลายทาง" />
        <div className="px-2 pb-3">{data ? <Topology data={data} /> : <Skeleton className="m-4 h-56" />}</div>
      </Panel>

      <Tabs value={tab} onValueChange={(v) => url.set({ tab: v === "containers" ? null : v })}>
        <TabsList
          items={[
            { value: "containers", label: "Containers", count: containers.length },
            { value: "network", label: "เครือข่ายและ CDN" },
            { value: "host", label: "บริการบนเครื่อง", count: data?.snapshot?.services.length },
            { value: "alerts", label: "แจ้งเตือน" },
          ]}
        />
        <TabsContent value="containers" className="pt-4">
          <div className="mb-4 flex flex-wrap items-center gap-2">
            {(
              [
                ["r9", "R9 CLOUD"],
                ["other", "เว็บและบริการอื่น"],
                ["all", "ทั้งหมด"],
              ] as const
            ).map(([value, label]) => (
              <button
                key={value}
                type="button"
                aria-pressed={scope === value}
                onClick={() => url.set({ scope: value === "r9" ? null : value })}
                className={`h-8 rounded-full border px-3 text-[13px] transition-colors ${scope === value ? "border-primary bg-primary-soft text-primary" : "border-border text-muted hover:text-fg"}`}
              >
                {label}
              </button>
            ))}
            {!control ? <span className="text-[12px] text-muted">ดูได้อย่างเดียว เฉพาะ Owner สั่งเปิด ปิด หรือรีสตาร์ตได้</span> : !me?.mfa.verified ? <Badge tone="warning">ต้องเข้าด้วย MFA ก่อนสั่งงาน</Badge> : null}
          </div>
          {!data ? (
            <div className="grid gap-4 md:grid-cols-2 xl:grid-cols-3">
              {[0, 1, 2].map((i) => (
                <Skeleton key={i} className="h-60" />
              ))}
            </div>
          ) : shown.length === 0 ? (
            <Panel>
              <p className="p-6 text-center text-[13px] text-muted">ไม่มี container ในกลุ่มนี้</p>
            </Panel>
          ) : (
            <div className="grid gap-4 md:grid-cols-2 xl:grid-cols-3">
              {shown.map((c) => (
                <ContainerCard key={c.id} c={c} history={live.containers[c.id] ?? []} control={control} noStop={noStop.includes(c.short)} />
              ))}
            </div>
          )}
        </TabsContent>
        <TabsContent value="network" className="grid gap-6 pt-4">
          <Panel>
            <PanelHeader title="CDN streaming สด" description="ข้อมูลที่ Tunnel ส่งออกไป Cloudflare (ทั้งหมด) และที่ Media ส่งเสียงกับปก วัดจาก container จริงทุก 5 วินาที" />
            <div className="grid gap-6 p-4 lg:grid-cols-2">
              {cdnRows.length > 1 ? (
                <TimeChart title="ส่งออก (KB/s)" data={cdnRows} x="at" height={200} formatX={(v) => clock.format(v)} formatY={(v) => rate(v * 1024)}
                  series={[{ key: "edge", label: "Tunnel → CDN", slot: 1 }, { key: "media", label: "Media", slot: 3 }, { key: "api", label: "API", slot: 2 }]} />
              ) : (
                <p className="text-[13px] text-muted">กำลังรอข้อมูลสดจาก container กราฟจะเริ่มวิ่งภายในไม่กี่วินาที</p>
              )}
              {netRows.length > 1 ? (
                <TimeChart title="เครือข่ายของเครื่อง (KB/s)" data={netRows} x="at" height={200} formatX={(v) => clock.format(v)} formatY={(v) => rate(v * 1024)}
                  series={[{ key: "rx", label: "ขาเข้า", slot: 1 }, { key: "tx", label: "ขาออก", slot: 2 }]} />
              ) : (
                <p className="text-[13px] text-muted">กำลังรอข้อมูลเครือข่ายของเครื่อง</p>
              )}
            </div>
            <div className="grid grid-cols-2 gap-px border-t border-border bg-border md:grid-cols-4">
              {[
                ["คนใช้งานอยู่ (5 นาที)", formatNumber(data?.cdn.listeners ?? 0), Headphones],
                ["การฟัง/ดาวน์โหลด (5 นาที)", formatNumber(data?.cdn.events5m ?? 0), Globe2],
                ["Media ส่งออก", rate(data?.cdn.mediaOut ?? 0), Network],
                ["CDN รับเข้า", rate(data?.cdn.edgeIn ?? 0), Network],
              ].map(([label, value, Icon]) => {
                const I = Icon as typeof Network;
                return (
                  <div key={label as string} className="flex items-center gap-3 bg-surface px-4 py-3">
                    <I className="size-4 text-muted" />
                    <div>
                      <p className="num text-[16px] font-semibold">{value as string}</p>
                      <p className="text-[12px] text-muted">{label as string}</p>
                    </div>
                  </div>
                );
              })}
            </div>
          </Panel>
          <Cloudflare cf={overview.data?.cloudflare} />
        </TabsContent>
        <TabsContent value="host" className="grid gap-6 pt-4 lg:grid-cols-[2fr_1fr]">
          <HostServices services={data?.snapshot?.services ?? []} />
          <Panel>
            <PanelHeader title="พื้นที่ของ Docker" description="อัปเดตทุก 5 นาที" />
            <dl className="grid gap-3 p-4 text-[13px]">
              {[
                ["Images", data?.snapshot?.totals.images ? `${formatNumber(data.snapshot.totals.images.count)} รายการ · ${formatBytes(data.snapshot.totals.images.bytes)}` : "—"],
                ["Volumes", data?.snapshot?.totals.volumes ? `${formatNumber(data.snapshot.totals.volumes.count)} รายการ · ${formatBytes(data.snapshot.totals.volumes.bytes)}` : "—"],
                ["Build cache", data?.snapshot?.totals.buildCache != null ? formatBytes(data.snapshot.totals.buildCache) : "—"],
                ["ดิสก์ของ containers", formatBytes(containers.reduce((n, c) => n + c.size, 0))],
              ].map(([k, v]) => (
                <div key={k} className="flex items-center justify-between gap-3 border-b border-border pb-2 last:border-0">
                  <dt className="text-muted">{k}</dt>
                  <dd className="num">{v}</dd>
                </div>
              ))}
            </dl>
          </Panel>
        </TabsContent>
        <TabsContent value="alerts" className="pt-4">
          <Alerts />
        </TabsContent>
      </Tabs>
    </>
  );
}

export default function Page() {
  return (
    <Suspense>
      <ServerPage />
    </Suspense>
  );
}
