"use client";

import { BrandIcon, osBrand } from "@/components/brand-icon";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { ExternalLink, RefreshCw } from "lucide-react";
import { useState } from "react";
import { useConfirm } from "@/components/confirm";
import { Empty, PageHeader, QueryError } from "@/components/page";
import { Badge, StatusBadge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Select } from "@/components/ui/field";
import { Panel, PanelHeader, Skeleton } from "@/components/ui/panel";
import type { Release, Releases } from "@/features/types";
import { api } from "@/lib/api";
import { formatBytes, formatDateTime, formatNumber, formatRelative } from "@/lib/format";
import { useAction } from "@/lib/mutate";
import { can, canNow } from "@/lib/perms";
import { keys } from "@/lib/realtime/handlers";
import { useMe } from "@/providers/app-providers";

const OS: Record<string, string> = { macos: "macOS", windows: "Windows", manifest: "Updater manifest", other: "อื่นๆ" };
const ACTIONS: Record<string, string> = { publish: "เผยแพร่", unpublish: "เปลี่ยนเป็น draft", beta: "ย้ายไป Beta", stable: "ย้ายไป Stable" };

export default function ReleasesPage() {
  const [chosenChannel, setChosenChannel] = useState("");
  const me = useMe();
  const client = useQueryClient();
  const confirm = useConfirm();
  const q = useQuery({ queryKey: keys.releases, queryFn: () => api<Releases>("v1/admin/releases") });
  const change = useAction((input: { id: number; action: string; reason: string }) => api(`v1/admin/releases/${input.id}`, { method: "POST", body: { action: input.action, reason: input.reason } }), {
    success: "อัปเดต release แล้ว",
    invalidate: [keys.releases],
  });
  const refresh = async () => {
    const fresh = await api<Releases>("v1/admin/releases?refresh=true");
    client.setQueryData(keys.releases, fresh);
  };
  const d = q.data;
  const channel = chosenChannel || d?.defaultChannel || "stable";
  const visibleReleases = d?.releases.filter((release) => channel === "all" || release.draft || release.channel === channel) ?? [];
  const canPublish = !!d?.canPublish && canNow(me, "releases.publish");

  const ask = (release: Release, action: string) =>
    confirm.ask(
      { title: `${ACTIONS[action]} ${release.tag}`, description: "เปลี่ยนสถานะบน GitHub ทันที ผู้ใช้แอปจะเห็นผลในการตรวจอัปเดตครั้งถัดไป ลายเซ็นของไฟล์ไม่เปลี่ยน", confirmLabel: ACTIONS[action]!, reason: true, destructive: action === "unpublish" },
      (reason) => change.mutateAsync({ id: release.id, action, reason }).then(() => undefined),
    );

  return (
    <>
      <PageHeader
        title="Desktop Releases"
        description={d ? `จาก GitHub ${d.repo} · ดึงข้อมูล ${formatRelative(d.fetchedAt)}` : "รุ่นของแอป R9-CLOUD ที่เผยแพร่ผ่าน updater"}
        actions={
          <Button onClick={() => void refresh()}>
            <RefreshCw /> ดึงข้อมูลใหม่
          </Button>
        }
      />
      {q.error ? (
        <Panel>
          <QueryError error={q.error} retry={() => void q.refetch()} />
        </Panel>
      ) : !d ? (
        <Skeleton className="h-64" />
      ) : (
        <div className="grid gap-6">
          <Panel>
            <PanelHeader title="สิ่งที่แอปได้รับตอนนี้" description="latest.json ที่ updater ของแอปอ่าน" />
            {d.manifest ? (
              <div className="grid gap-3 p-4 text-[13px]">
                <p>
                  เวอร์ชัน <span className="num font-semibold">{d.manifest.version}</span> · เผยแพร่ {formatDateTime(Date.parse(d.manifest.pubDate))}
                </p>
                <ul className="flex flex-wrap gap-2">
                  {d.manifest.platforms.map((p) => (
                    <li key={p.target}>{p.signed ? <StatusBadge tone="success" label={`${p.target} · มีลายเซ็น`} /> : <StatusBadge tone="destructive" label={`${p.target} · ไม่มีลายเซ็น`} />}</li>
                  ))}
                </ul>
              </div>
            ) : (
              <Empty title="ไม่พบ latest.json">updater ของแอปจะไม่พบอัปเดตจนกว่าจะมี release ที่มี latest.json</Empty>
            )}
          </Panel>
          {!d.canPublish && can(me, "releases.publish") ? <p className="text-[13px] text-muted">โหมดอ่านอย่างเดียว: ตั้ง RELEASES_ADMIN_TOKEN บนเซิร์ฟเวอร์เพื่อเผยแพร่หรือย้ายช่องทางจากที่นี่</p> : null}
          <Select aria-label="ช่องทางอัปเดต" value={channel} onChange={(e) => setChosenChannel(e.target.value)} className="w-44">
            <option value="stable">Stable</option>
            <option value="beta">Beta</option>
            <option value="all">ทุกช่องทาง</option>
          </Select>
          {!visibleReleases.length && <Empty title="ไม่มีรุ่นในช่องทางนี้" />}
          {visibleReleases.map((r) => (
            <Panel key={r.id}>
              <PanelHeader
                title={
                  <span className="flex flex-wrap items-center gap-2">
                    {r.name || r.tag}
                    <Badge tone={r.channel === "stable" ? "primary" : "warning"}>{r.channel === "stable" ? "Stable" : "Beta"}</Badge>
                    {r.draft ? <Badge>Draft</Badge> : null}
                  </span>
                }
                description={r.publishedAt ? `เผยแพร่ ${formatDateTime(Date.parse(r.publishedAt))}` : `สร้าง ${formatDateTime(Date.parse(r.createdAt))}`}
                actions={
                  <>
                    {canPublish ? (
                      <>
                        {r.draft ? (
                          <Button size="sm" variant="primary" onClick={() => ask(r, "publish")}>
                            เผยแพร่
                          </Button>
                        ) : (
                          <Button size="sm" onClick={() => ask(r, r.channel === "stable" ? "beta" : "stable")}>
                            {r.channel === "stable" ? "ย้ายไป Beta" : "ย้ายไป Stable"}
                          </Button>
                        )}
                      </>
                    ) : null}
                    <a href={r.url} target="_blank" rel="noreferrer" className="inline-flex h-8 items-center gap-1.5 rounded-[var(--radius-control)] px-2.5 text-[13px] text-muted hover:bg-surface-2 hover:text-fg">
                      GitHub <ExternalLink className="size-3.5" />
                    </a>
                  </>
                }
              />
              <div className="grid gap-4 p-4 lg:grid-cols-[1fr_1fr]">
                <div className="max-h-56 overflow-y-auto text-[13px] whitespace-pre-line text-muted">{r.changelog?.trim() || "ไม่มีบันทึกการเปลี่ยนแปลง"}</div>
                <table className="w-full self-start text-[13px]">
                  <thead>
                    <tr className="text-left text-[12px] text-muted">
                      <th className="py-1.5 font-medium">ไฟล์</th>
                      <th className="py-1.5 font-medium">แพลตฟอร์ม</th>
                      <th className="py-1.5 text-right font-medium">ขนาด</th>
                      <th className="py-1.5 text-right font-medium">ดาวน์โหลด</th>
                    </tr>
                  </thead>
                  <tbody>
                    {r.assets
                      .filter((a) => !a.signature)
                      .map((a) => (
                        <tr key={a.name} className="border-t border-border">
                          <td className="max-w-0 truncate py-1.5 pr-2">{a.name}</td>
                          <td className="py-1.5">
                            {osBrand(a.os) ? <BrandIcon brand={osBrand(a.os)!} className="mr-1.5 inline align-[-2px]" size={14} /> : null}
                            {OS[a.os] ?? a.os}
                            {a.arch ? ` ${a.arch}` : ""}
                          </td>
                          <td className="num py-1.5 text-right">{formatBytes(a.bytes)}</td>
                          <td className="num py-1.5 text-right">{formatNumber(a.downloads)}</td>
                        </tr>
                      ))}
                  </tbody>
                </table>
              </div>
            </Panel>
          ))}
        </div>
      )}
      {confirm.dialog}
    </>
  );
}
