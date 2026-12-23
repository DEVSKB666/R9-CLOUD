"use client";

import { BrandIcon, osBrand } from "@/components/brand-icon";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { ExternalLink, PencilLine, RefreshCw } from "lucide-react";
import { useState } from "react";
import { useConfirm } from "@/components/confirm";
import { Empty, PageHeader, QueryError } from "@/components/page";
import { Badge, StatusBadge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Select, Textarea } from "@/components/ui/field";
import { Dialog, DialogContent } from "@/components/ui/overlay";
import { Panel, PanelHeader, Skeleton } from "@/components/ui/panel";
import type { AppInstalls, Release, Releases } from "@/features/types";
import { api } from "@/lib/api";
import { formatBytes, formatDateTime, formatNumber, formatRelative } from "@/lib/format";
import { useAction } from "@/lib/mutate";
import { can, canNow } from "@/lib/perms";
import { keys } from "@/lib/realtime/handlers";
import { useMe } from "@/providers/app-providers";

const OS: Record<string, string> = { macos: "macOS", windows: "Windows", manifest: "Updater manifest", other: "อื่นๆ" };
const ACTIONS: Record<string, string> = { publish: "เผยแพร่", unpublish: "เปลี่ยนเป็น draft", beta: "ย้ายไป Beta", stable: "ย้ายไป Stable" };
const TARGET: Record<string, string> = { windows: "Windows", darwin: "macOS", linux: "Linux" };

/** Installations by version: one row per version, platforms and channels side by side. */
function VersionsInUse({ installs, delivery }: { installs: AppInstalls[]; delivery: Releases["delivery"] }) {
  const total = installs.reduce((n, i) => n + i.installs, 0);
  const versions = [...new Set(installs.map((i) => i.version))];
  const latest = new Set([delivery?.stable?.version, delivery?.beta?.version].filter(Boolean));
  return (
    <table className="w-full text-[13px]">
      <thead>
        <tr className="text-left text-[12px] text-muted">
          <th className="px-4 py-2 font-medium">เวอร์ชัน</th>
          <th className="px-4 py-2 font-medium">แพลตฟอร์ม</th>
          <th className="px-4 py-2 font-medium">ช่องทาง</th>
          <th className="px-4 py-2 text-right font-medium">เครื่อง</th>
          <th className="px-4 py-2 text-right font-medium">สัดส่วน</th>
          <th className="px-4 py-2 text-right font-medium">พบล่าสุด</th>
        </tr>
      </thead>
      <tbody>
        {versions.map((version) => {
          const rows = installs.filter((i) => i.version === version);
          const count = rows.reduce((n, i) => n + i.installs, 0);
          const seen = Math.max(...rows.map((i) => i.lastSeen));
          return (
            <tr key={version} className="border-t border-border">
              <td className="px-4 py-2">
                <span className="num font-semibold">{version}</span>
                {latest.has(version) ? <Badge tone="success" className="ml-2">ล่าสุด</Badge> : null}
              </td>
              <td className="px-4 py-2 text-muted">{[...new Set(rows.map((r) => TARGET[r.target] ?? r.target))].join(", ")}</td>
              <td className="px-4 py-2 text-muted">{[...new Set(rows.map((r) => (r.channel === "beta" ? "Beta" : "Stable")))].join(", ")}</td>
              <td className="num px-4 py-2 text-right">{formatNumber(count)}</td>
              <td className="num px-4 py-2 text-right">{total ? Math.round((count / total) * 100) : 0}%</td>
              <td className="px-4 py-2 text-right text-muted">{formatRelative(seen)}</td>
            </tr>
          );
        })}
      </tbody>
    </table>
  );
}

export default function ReleasesPage() {
  const [chosenChannel, setChosenChannel] = useState("");
  const [editing, setEditing] = useState<{ release: Release; notes: string; reason: string } | null>(null);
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
  const saveNotes = useAction((input: { id: number; notes: string; reason: string }) => api(`v1/admin/releases/${input.id}`, { method: "POST", body: { action: "notes", notes: input.notes, reason: input.reason } }), {
    success: "บันทึกรายละเอียดอัปเดตแล้ว",
    invalidate: [keys.releases],
  });
  const d = q.data;
  // Every version by default: Beta builds come out on each merge and would
  // otherwise be hidden behind the Stable filter.
  const channel = chosenChannel || "all";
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
            <PanelHeader title="แอปได้รับเวอร์ชันไหน" description="แอปถามเซิร์ฟเวอร์ตามช่องทางที่ผู้ใช้เลือก แอปที่เปิดอยู่จะแจ้งพร้อมเสียงภายในหนึ่งนาทีหลังเผยแพร่" />
            <div className="grid gap-4 p-4 sm:grid-cols-3">
              {(["stable", "beta"] as const).map((ch) => {
                const v = d.delivery?.[ch];
                return (
                  <div key={ch} className="grid gap-1">
                    <span className="text-[12px] text-muted">
                      {ch === "stable" ? "Stable" : "Beta"}
                      {d.defaultChannel === ch ? " (ค่าเริ่มต้น)" : ""}
                    </span>
                    {v ? (
                      <>
                        <span className="num text-[18px] font-semibold">{v.version}</span>
                        <span className="text-[12px] text-muted">{v.publishedAt ? `เผยแพร่ ${formatRelative(Date.parse(v.publishedAt))}` : ""}</span>
                      </>
                    ) : (
                      <span className="text-[13px] text-muted">ยังไม่มีรุ่นในช่องทางนี้</span>
                    )}
                  </div>
                );
              })}
              <div className="grid gap-1">
                <span className="text-[12px] text-muted">เวอร์ชันขั้นต่ำ</span>
                <span className="num text-[18px] font-semibold">{d.minimumVersion || "ไม่บังคับ"}</span>
                <span className="text-[12px] text-muted">ตั้งได้ที่ Settings</span>
              </div>
            </div>
          </Panel>
          <Panel>
            <PanelHeader title="เวอร์ชันที่ผู้ใช้ใช้อยู่" description="นับจากเครื่องที่ตรวจหาอัปเดตใน 30 วันล่าสุด ไม่ระบุตัวตนผู้ใช้" />
            {d.installs?.length ? <VersionsInUse installs={d.installs} delivery={d.delivery} /> : <Empty title="ยังไม่มีข้อมูล">จะเริ่มนับเมื่อแอปเวอร์ชันใหม่ตรวจหาอัปเดต</Empty>}
          </Panel>
          <Panel>
            <PanelHeader title="Updater manifest สำรอง" description="latest.json ของรุ่น Stable ล่าสุดบน GitHub ใช้เมื่อเซิร์ฟเวอร์ตอบไม่ได้" />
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
          {!visibleReleases.length &&
            (d.releases.length ? (
              <Empty title="ไม่มีเวอร์ชันในช่องทางนี้" />
            ) : (
              <Empty title="ยังไม่มีแอปเวอร์ชันที่เผยแพร่">ทุกครั้งที่ merge เข้า main ระบบจะ build เวอร์ชัน Beta ใหม่ให้ Mac และ Windows พร้อมรายละเอียดสิ่งที่แก้จาก pull request แล้วแสดงที่นี่</Empty>
            ))}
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
                        <Button size="sm" variant="ghost" onClick={() => setEditing({ release: r, notes: r.changelog ?? "", reason: "" })}>
                          <PencilLine /> แก้รายละเอียด
                        </Button>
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
      <Dialog open={!!editing} onOpenChange={(open) => !open && setEditing(null)}>
        {editing ? (
          <DialogContent wide title={`รายละเอียดอัปเดต ${editing.release.tag}`} description="ผู้ใช้เห็นข้อความนี้ในแอปตอนมีอัปเดต และในหน้า release บน GitHub รองรับ Markdown">
            <form
              className="grid gap-3"
              onSubmit={(e) => {
                e.preventDefault();
                void saveNotes.mutateAsync({ id: editing.release.id, notes: editing.notes, reason: editing.reason }).then(() => setEditing(null));
              }}
            >
              <Textarea aria-label="รายละเอียดอัปเดต" rows={14} maxLength={20000} value={editing.notes} onChange={(e) => setEditing({ ...editing, notes: e.target.value })} />
              <Textarea aria-label="เหตุผล" rows={2} placeholder="เหตุผลที่แก้ อย่างน้อย 8 ตัวอักษร (บันทึกใน Audit Log)" value={editing.reason} onChange={(e) => setEditing({ ...editing, reason: e.target.value })} />
              <div className="flex justify-end gap-2">
                <Button type="button" onClick={() => setEditing(null)}>
                  ยกเลิก
                </Button>
                <Button type="submit" variant="primary" disabled={saveNotes.isPending || editing.reason.trim().length < 8}>
                  บันทึก
                </Button>
              </div>
            </form>
          </DialogContent>
        ) : null}
      </Dialog>
    </>
  );
}
