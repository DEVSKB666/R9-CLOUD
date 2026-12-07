"use client";

import { Play, RotateCw, Square } from "lucide-react";
import { useState } from "react";
import { Area, AreaChart, ResponsiveContainer, YAxis } from "recharts";
import { ConfirmDialog } from "@/components/confirm";
import { ServiceIcon, serviceLabel } from "@/components/system-icons";
import { Badge, StatusBadge, type Tone } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Tip } from "@/components/ui/overlay";
import { Panel } from "@/components/ui/panel";
import { api } from "@/lib/api";
import { formatBytes, formatDuration, formatNumber } from "@/lib/format";
import { useAction } from "@/lib/mutate";
import { useNow } from "@/lib/use-now";
import type { ContainerPoint, ContainerView, HostService } from "@/lib/realtime/server-live";

type Action = "start" | "stop" | "restart";

const VERB: Record<Action, string> = { start: "เปิด", stop: "ปิด", restart: "รีสตาร์ต" };

export function stateOf(c: ContainerView): { tone: Tone; label: string } {
  if (c.state !== "running") return { tone: c.state === "exited" && c.exitCode === 0 ? "neutral" : "destructive", label: c.state === "exited" ? "หยุดอยู่" : c.state };
  if (c.health === "unhealthy") return { tone: "destructive", label: "ไม่ผ่าน health check" };
  if (c.health === "starting") return { tone: "warning", label: "กำลังเริ่ม" };
  return { tone: "success", label: c.health === "healthy" ? "ปกติ" : "ทำงานอยู่" };
}

function Bar({ value, max, label, detail }: { value: number; max: number | null; label: string; detail: string }) {
  const ratio = max ? Math.min(1, value / max) : null;
  const color = ratio === null ? "var(--primary)" : ratio >= 0.9 ? "var(--destructive)" : ratio >= 0.75 ? "var(--warning)" : "var(--primary)";
  return (
    <div className="grid gap-1">
      <div className="flex items-baseline justify-between gap-2 text-[12px]">
        <span className="text-muted">{label}</span>
        <span className="num text-fg">{detail}</span>
      </div>
      <div className="h-1.5 overflow-hidden rounded-full bg-surface-2" aria-hidden>
        <div className="h-full rounded-full transition-[width] duration-700 ease-out motion-reduce:transition-none" style={{ width: `${Math.max(2, (ratio ?? 0) * 100)}%`, background: color }} />
      </div>
    </div>
  );
}

function Spark({ points, field }: { points: ContainerPoint[]; field: "cpu" | "mem" | "tx" }) {
  if (points.length < 2) return <div className="h-9" aria-hidden />;
  return (
    <div className="h-9" aria-hidden>
      <ResponsiveContainer width="100%" height="100%">
        <AreaChart data={points} margin={{ top: 2, right: 0, bottom: 0, left: 0 }}>
          <YAxis hide domain={[0, "auto"]} />
          <Area type="monotone" dataKey={field} stroke="var(--series-1)" strokeWidth={1.5} fill="var(--series-1)" fillOpacity={0.12} dot={false} isAnimationActive={false} />
        </AreaChart>
      </ResponsiveContainer>
    </div>
  );
}

function tag(image: string) {
  const at = image.lastIndexOf(":");
  const name = image.split("/").at(-1) ?? image;
  return at > image.lastIndexOf("/") ? { name: name.split(":")[0], tag: image.slice(at + 1) } : { name, tag: image.startsWith("sha256") ? "" : "" };
}

export function ContainerCard({ c, history, control, noStop }: { c: ContainerView; history: ContainerPoint[]; control: boolean; noStop: boolean }) {
  const [action, setAction] = useState<Action | null>(null);
  const run = useAction(({ act, reason }: { act: Action; reason: string }) => api(`v1/admin/server/containers/${c.id}/${act}`, { method: "POST", body: { reason, confirm: c.critical ? c.short : "" } }), {
    success: `ส่งคำสั่ง${action ? VERB[action] : ""} ${c.short} แล้ว`,
  });
  const status = stateOf(c);
  const running = c.state === "running";
  const cpuMax = c.cpuLimit ? c.cpuLimit * 100 : null;
  const now = useNow();
  const uptime = running && c.startedAt && now ? formatDuration(now - c.startedAt) : null;
  const image = tag(c.image);
  const label = serviceLabel(c.short, c.image);

  return (
    <Panel className="flex flex-col">
      <div className="flex items-start gap-3 p-4 pb-3">
        <ServiceIcon name={c.short} image={c.image} size={40} />
        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-center gap-2">
            <h3 className="truncate text-[15px] font-semibold">{c.short}</h3>
            <StatusBadge tone={status.tone} label={status.label} />
            {c.critical ? <Badge tone="warning">สำคัญ</Badge> : null}
          </div>
          <p className="truncate text-[12px] text-muted">{label || c.name}</p>
          <p className="num mt-0.5 truncate text-[11.5px] text-muted" title={c.image}>
            {image.name}
            {image.tag ? <span className="text-fg">:{image.tag.slice(0, 12)}</span> : null}
          </p>
        </div>
      </div>
      {running ? (
        <div className="grid gap-3 px-4">
          <Bar label="CPU" value={c.cpu} max={cpuMax} detail={`${c.cpu.toFixed(1)}%${c.cpuLimit ? ` / ${c.cpuLimit * 100}%` : ""}`} />
          <Bar label="แรม" value={c.mem} max={c.memLimit} detail={`${formatBytes(c.mem)}${c.memLimit ? ` / ${formatBytes(c.memLimit)}` : ""}`} />
          <Spark points={history} field="cpu" />
          <dl className="grid grid-cols-3 gap-2 text-[12px]">
            <div>
              <dt className="text-muted">เข้า</dt>
              <dd className="num">{formatBytes(c.rxRate)}/s</dd>
            </div>
            <div>
              <dt className="text-muted">ออก</dt>
              <dd className="num">{formatBytes(c.txRate)}/s</dd>
            </div>
            <div>
              <dt className="text-muted">ทำงานมา</dt>
              <dd className="num">{uptime ?? "—"}</dd>
            </div>
          </dl>
        </div>
      ) : (
        <p className="px-4 text-[13px] text-muted">{c.status}</p>
      )}
      <div className="mt-auto flex flex-wrap items-center justify-between gap-2 border-t border-border px-4 py-2.5 mt-3">
        <span className="num text-[11.5px] text-muted">
          {c.restarts > 0 ? `รีสตาร์ต ${formatNumber(c.restarts)} ครั้ง · ` : ""}
          {c.size > 0 ? `ดิสก์ ${formatBytes(c.size)} · ` : ""}
          {c.imageSize > 0 ? `image ${formatBytes(c.imageSize)}` : `${formatNumber(c.pids)} process`}
        </span>
        {control ? (
          <div className="flex gap-1">
            {running ? (
              <>
                <Tip label={`รีสตาร์ต ${c.short}`}>
                  <Button size="sm" variant="ghost" aria-label={`รีสตาร์ต ${c.short}`} onClick={() => setAction("restart")}>
                    <RotateCw className="size-3.5" />
                  </Button>
                </Tip>
                {noStop ? null : (
                  <Tip label={`ปิด ${c.short}`}>
                    <Button size="sm" variant="ghost" aria-label={`ปิด ${c.short}`} onClick={() => setAction("stop")}>
                      <Square className="size-3.5" />
                    </Button>
                  </Tip>
                )}
              </>
            ) : (
              <Button size="sm" variant="ghost" onClick={() => setAction("start")}>
                <Play className="size-3.5" />
                เปิด
              </Button>
            )}
          </div>
        ) : null}
      </div>
      {action ? (
        <ConfirmDialog
          open
          onOpenChange={(open) => !open && setAction(null)}
          options={{
            title: `${VERB[action]} ${c.short}`,
            description:
              action === "stop"
                ? `${c.short} จะหยุดจนกว่าจะสั่งเปิดอีกครั้ง ${label ? `(${label}) ` : ""}คำสั่งนี้บันทึกใน Audit log และแจ้งไป Discord`
                : `${c.short} จะ${action === "restart" ? "หยุดแล้วเริ่มใหม่ ใช้เวลาไม่กี่วินาที" : "เริ่มทำงาน"} คำสั่งนี้บันทึกใน Audit log และแจ้งไป Discord`,
            confirmLabel: VERB[action],
            destructive: action !== "start",
            reason: true,
            typeToConfirm: c.critical ? c.short : undefined,
          }}
          onConfirm={(reason) => run.mutateAsync({ act: action, reason }).then(() => undefined)}
        />
      ) : null}
    </Panel>
  );
}

/** Host services (systemd), read from cgroups. Shown for context; not controlled here. */
export function HostServices({ services }: { services: HostService[] }) {
  const most = Math.max(1, ...services.map((s) => s.mem));
  return (
    <Panel>
      <div className="border-b border-border px-4 py-3">
        <h3 className="text-[15px] font-semibold">บริการบนเครื่อง (นอก Docker)</h3>
        <p className="text-[13px] text-muted">อ่านจาก cgroup ของระบบ แสดงแรมที่ใช้จริง (ไม่รวม cache) สั่งเปิดปิดจากหน้านี้ไม่ได้</p>
      </div>
      {services.length === 0 ? (
        <p className="p-4 text-[13px] text-muted">ยังไม่มีข้อมูลบริการบนเครื่อง</p>
      ) : (
        <ul className="divide-y divide-border">
          {services.map((s) => (
            <li key={s.name} className="flex items-center gap-3 px-4 py-2.5">
              <ServiceIcon name={s.name} size={30} />
              <div className="min-w-0 flex-1">
                <div className="flex items-baseline justify-between gap-3">
                  <span className="truncate text-[13px] font-medium">{s.name}</span>
                  <span className="num text-[12.5px]">{formatBytes(s.mem)}</span>
                </div>
                <div className="mt-1 flex items-center gap-3">
                  <div className="h-1 flex-1 overflow-hidden rounded-full bg-surface-2" aria-hidden>
                    <div className="h-full rounded-full bg-[var(--series-2)]" style={{ width: `${(s.mem / most) * 100}%` }} />
                  </div>
                  <span className="num w-24 text-right text-[11.5px] text-muted">
                    CPU {s.cpu.toFixed(1)}%{s.oomKills > 0 ? ` · OOM ${s.oomKills}` : ""}
                  </span>
                </div>
                {serviceLabel(s.name) ? <p className="text-[11.5px] text-muted">{serviceLabel(s.name)}</p> : null}
              </div>
            </li>
          ))}
        </ul>
      )}
    </Panel>
  );
}
