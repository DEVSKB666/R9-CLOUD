"use client";

import { useSyncExternalStore } from "react";
import { BrandIcon } from "@/components/brand-icon";
import { AppArt, ContainersArt, DatabaseArt, EdgeArt, ServerArt } from "@/components/system-icons";
import { formatBytes, formatNumber } from "@/lib/format";
import type { ContainerView, ServerPayload } from "@/lib/realtime/server-live";

type Tone = "ok" | "warn" | "down" | "idle";

const TONE: Record<Tone, string> = {
  ok: "var(--success)",
  warn: "var(--warning)",
  down: "var(--destructive)",
  idle: "var(--border-strong)",
};

const WORKERS = ["derive", "import", "covers", "waveforms", "worker", "catalog-previews"];

function toneOf(list: ContainerView[]): Tone {
  if (list.length === 0) return "idle";
  if (list.some((c) => c.state !== "running" || c.health === "unhealthy")) return list.every((c) => c.state !== "running") ? "down" : "warn";
  if (list.some((c) => c.health === "starting")) return "warn";
  return "ok";
}

function rate(bytes: number) {
  return `${formatBytes(Math.max(0, bytes))}/s`;
}

function useReducedMotion() {
  return useSyncExternalStore(
    (notify) => {
      const query = window.matchMedia("(prefers-reduced-motion: reduce)");
      query.addEventListener("change", notify);
      return () => query.removeEventListener("change", notify);
    },
    () => window.matchMedia("(prefers-reduced-motion: reduce)").matches,
    () => true,
  );
}

/** Faster dots for more traffic; nothing moves when the link is quiet. */
function duration(bytesPerSec: number) {
  return Math.min(6, Math.max(0.7, 6 - 1.05 * Math.log10(bytesPerSec + 10)));
}

interface NodeSpec {
  key: string;
  x: number;
  y: number;
  art: React.ReactNode;
  title: string;
  detail: string;
  tone: Tone;
}

const W = 168;
const H = 72;

function Node({ n }: { n: NodeSpec }) {
  return (
    <foreignObject x={n.x} y={n.y} width={W} height={H}>
      <div
        className="flex h-full items-center gap-2.5 rounded-[12px] border bg-surface px-2.5 shadow-[0_6px_18px_-10px_rgb(0_0_0/0.35)]"
        style={{ borderColor: n.tone === "ok" || n.tone === "idle" ? "var(--border)" : TONE[n.tone] }}
      >
        <span className="shrink-0">{n.art}</span>
        <span className="min-w-0">
          <span className="flex items-center gap-1.5">
            <span className="size-1.5 shrink-0 rounded-full" style={{ background: TONE[n.tone] }} aria-hidden />
            <span className="truncate text-[12.5px] font-semibold text-fg">{n.title}</span>
          </span>
          <span className="num block truncate text-[11.5px] text-muted">{n.detail}</span>
        </span>
      </div>
    </foreignObject>
  );
}

function Link({ from, to, bytes, tone, still, label }: { from: NodeSpec; to: NodeSpec; bytes: number; tone: Tone; still: boolean; label: string }) {
  const x1 = from.x + W;
  const y1 = from.y + H / 2;
  const x2 = to.x;
  const y2 = to.y + H / 2;
  const mid = (x1 + x2) / 2;
  const d = `M${x1},${y1} C${mid},${y1} ${mid},${y2} ${x2},${y2}`;
  const active = bytes >= 64 && tone !== "down";
  const color = tone === "down" ? TONE.down : tone === "warn" ? TONE.warn : "var(--primary)";
  const dur = duration(bytes);
  return (
    <g>
      <path d={d} fill="none" stroke="var(--border)" strokeWidth={6} strokeLinecap="round" opacity={0.6} />
      <path
        d={d}
        fill="none"
        stroke={color}
        strokeWidth={2}
        strokeLinecap="round"
        strokeDasharray={active ? "2 12" : "0"}
        opacity={active ? 0.9 : 0.35}
        className={active && !still ? "server-flow" : undefined}
        style={active && !still ? { animationDuration: `${dur}s` } : undefined}
      />
      {active && !still
        ? [0, 1, 2].map((k) => (
            <circle key={k} r={3.2} fill={color}>
              <animateMotion dur={`${dur * 1.6}s`} begin={`${(k * dur * 1.6) / 3}s`} repeatCount="indefinite" path={d} />
            </circle>
          ))
        : null}
      <text x={mid} y={(y1 + y2) / 2 - 8} textAnchor="middle" className="num fill-[var(--muted)] text-[11px]">
        {label}
      </text>
    </g>
  );
}

/** How a request reaches R9 CLOUD, with what is flowing on each link right now. */
export function Topology({ data }: { data: ServerPayload | null }) {
  const still = useReducedMotion();
  const containers = data?.snapshot?.containers ?? [];
  const by = (name: string) => containers.filter((c) => c.short === name);
  const workers = containers.filter((c) => WORKERS.includes(c.short));
  const cdn = data?.cdn;
  const api = by("api")[0];
  const media = by("media")[0];
  const postgres = by("postgres")[0];
  const tunnel = by("tunnel")[0];
  const running = workers.filter((w) => w.state === "running").length;
  const sum = (list: ContainerView[]) => list.reduce((n, c) => n + c.rxRate + c.txRate, 0);

  const nodes = {
    app: { key: "app", x: 8, y: 134, art: <AppArt size={44} />, title: "แอป R9-CLOUD", detail: `${formatNumber(cdn?.listeners ?? 0)} คนใช้งานอยู่`, tone: (cdn?.listeners ?? 0) > 0 ? "ok" : "idle" },
    edge: {
      key: "edge",
      x: 216,
      y: 134,
      art: (
        <span className="relative">
          <EdgeArt size={44} />
          <span className="absolute -right-1 -bottom-1 grid size-5 place-items-center rounded-full border border-border bg-surface">
            <BrandIcon brand="cloudflare" size={12} />
          </span>
        </span>
      ),
      title: "Cloudflare CDN",
      detail: rate(cdn?.edgeOut ?? 0),
      tone: tunnel ? toneOf([tunnel]) : "idle",
    },
    tunnel: { key: "tunnel", x: 424, y: 134, art: <ServerArt size={44} tone={tunnel && toneOf([tunnel]) !== "ok" ? "down" : "ok"} />, title: "VPS · Tunnel", detail: data?.host?.cpuPercent != null ? `CPU ${data.host.cpuPercent.toFixed(0)}%` : "—", tone: tunnel ? toneOf([tunnel]) : "idle" },
    api: { key: "api", x: 632, y: 30, art: <ServerArt size={44} tone={api ? (toneOf([api]) === "ok" ? "ok" : "down") : "warn"} />, title: "Core API", detail: api ? `${api.cpu.toFixed(0)}% CPU · ${formatBytes(api.mem)}` : "ไม่พบ", tone: api ? toneOf([api]) : "idle" },
    media: { key: "media", x: 632, y: 238, art: <ServerArt size={44} tone={media ? (toneOf([media]) === "ok" ? "ok" : "down") : "warn"} />, title: "Media สตรีม", detail: rate(media?.txRate ?? 0), tone: media ? toneOf([media]) : "idle" },
    db: { key: "db", x: 832, y: 30, art: <DatabaseArt size={44} />, title: "PostgreSQL", detail: postgres ? formatBytes(postgres.mem) : "ไม่พบ", tone: postgres ? toneOf([postgres]) : "idle" },
    workers: { key: "workers", x: 832, y: 238, art: <ContainersArt size={44} />, title: "Workers", detail: `ทำงาน ${running}/${workers.length}`, tone: toneOf(workers) },
  } satisfies Record<string, NodeSpec>;
  const n = nodes;

  return (
    <div className="overflow-x-auto">
      <svg viewBox="0 0 1008 340" className="block h-auto w-full min-w-[720px]" role="img" aria-label="แผนผังการเชื่อมต่อของ R9 CLOUD แบบสด">
        <Link from={n.app} to={n.edge} bytes={cdn?.edgeOut ?? 0} tone={n.edge.tone} still={still} label={rate(cdn?.edgeOut ?? 0)} />
        <Link from={n.edge} to={n.tunnel} bytes={cdn?.edgeOut ?? 0} tone={n.tunnel.tone} still={still} label="Tunnel" />
        <Link from={n.tunnel} to={n.api} bytes={(api?.txRate ?? 0) + (api?.rxRate ?? 0)} tone={n.api.tone} still={still} label={rate(api?.txRate ?? 0)} />
        <Link from={n.tunnel} to={n.media} bytes={media?.txRate ?? 0} tone={n.media.tone} still={still} label={rate(media?.txRate ?? 0)} />
        <Link from={n.api} to={n.db} bytes={sum(postgres ? [postgres] : [])} tone={n.db.tone} still={still} label={rate(sum(postgres ? [postgres] : []))} />
        <Link from={n.media} to={n.workers} bytes={sum(workers)} tone={n.workers.tone} still={still} label={rate(sum(workers))} />
        {Object.values(nodes).map((node) => (
          <Node key={node.key} n={node} />
        ))}
      </svg>
    </div>
  );
}
