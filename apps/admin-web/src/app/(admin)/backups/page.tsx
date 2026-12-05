"use client";

import { useQuery } from "@tanstack/react-query";
import { LifeBuoy } from "lucide-react";
import { useConfirm } from "@/components/confirm";
import { Empty, Mono, PageHeader, QueryError, Stat, StatRow } from "@/components/page";
import { StatusBadge, type Tone } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Panel, PanelHeader } from "@/components/ui/panel";
import type { Backups, BackupRun } from "@/features/types";
import { api } from "@/lib/api";
import { formatBytes, formatDateTime, formatDuration, formatRelative } from "@/lib/format";
import { useAction } from "@/lib/mutate";
import { can, canNow } from "@/lib/perms";
import { keys } from "@/lib/realtime/handlers";
import { useMe } from "@/providers/app-providers";

const STATUS: Record<Backups["status"], { tone: Tone; label: string; text: string }> = {
  ok: { tone: "success", label: "ปกติ", text: "backup ล่าสุดสำเร็จภายใน 26 ชั่วโมง" },
  failed: { tone: "destructive", label: "ล้มเหลว", text: "backup ครั้งล่าสุดไม่สำเร็จ ตรวจ log ของ backup timer บนเซิร์ฟเวอร์" },
  overdue: { tone: "warning", label: "เกินกำหนด", text: "ไม่มี backup ที่สำเร็จใน 26 ชั่วโมงที่ผ่านมา" },
  unknown: { tone: "neutral", label: "ไม่ทราบ", text: "ยังไม่มีรายงานจาก backup-production.sh ตรวจว่า timer ทำงานและ migration 019 ถูกติดตั้งแล้ว" },
};

export default function BackupsPage() {
  const me = useMe();
  const confirm = useConfirm();
  const q = useQuery({ queryKey: keys.backups, queryFn: () => api<Backups>("v1/admin/backups"), refetchInterval: 120_000 });
  const request = useAction((input: { snapshotId: string; reason: string }) => api("v1/admin/backups/restore-request", { method: "POST", body: input }), {
    success: "บันทึกคำขอกู้คืนแล้ว ทำตาม runbook บนเซิร์ฟเวอร์ต่อ",
    invalidate: [keys.notifications, keys.audit],
  });
  const d = q.data;
  const canRestore = can(me, "backups.restore");
  const restoreNow = canNow(me, "backups.restore");

  const ask = (run: BackupRun) =>
    confirm.ask(
      {
        title: `ขอกู้คืน snapshot ${run.snapshotId.slice(0, 12)}`,
        description: "การกู้คืนทำบนเซิร์ฟเวอร์ตาม runbook เท่านั้น เว็บนี้จะบันทึกคำขอใน Audit log และแจ้งทีม ไม่มีการเขียนทับข้อมูลจากที่นี่",
        confirmLabel: "บันทึกคำขอกู้คืน",
        destructive: true,
        reason: true,
        typeToConfirm: "RESTORE",
      },
      (reason) => request.mutateAsync({ snapshotId: run.snapshotId, reason }).then(() => undefined),
    );

  return (
    <>
      <PageHeader title="Backup & Recovery" description="Backup รายวันของฐานข้อมูลและ source index ด้วย restic ไปยังที่เก็บนอกเซิร์ฟเวอร์ (เข้ารหัสก่อนส่ง)" actions={d ? <StatusBadge tone={STATUS[d.status].tone} label={STATUS[d.status].label} /> : null} />
      {q.error ? (
        <Panel>
          <QueryError error={q.error} retry={() => void q.refetch()} />
        </Panel>
      ) : (
        <div className="grid gap-6">
          <StatRow>
            <Stat label="สถานะ" value={d ? STATUS[d.status].label : "–"} tone={d?.status === "failed" ? "destructive" : d?.status === "overdue" ? "warning" : undefined} hint={d ? STATUS[d.status].text : undefined} loading={q.isPending} />
            <Stat label="สำเร็จล่าสุด" value={d?.lastSuccess ? formatRelative(d.lastSuccess.finishedAt) : "–"} hint={d?.lastSuccess ? formatDateTime(d.lastSuccess.finishedAt) : undefined} loading={q.isPending} />
            <Stat label="ขนาดล่าสุด" value={formatBytes(d?.lastSuccess?.sizeBytes)} loading={q.isPending} />
            <Stat label="จำนวนครั้งที่บันทึก" value={d ? String(d.runs.length) : "–"} hint="100 ครั้งล่าสุด" loading={q.isPending} />
          </StatRow>
          <Panel>
            <PanelHeader title="ประวัติ backup" description={canRestore && !restoreNow ? "ต้องยืนยัน MFA ก่อนขอกู้คืน" : undefined} />
            {d && d.runs.length === 0 ? (
              <Empty title="ยังไม่มีประวัติ backup">{STATUS.unknown.text}</Empty>
            ) : (
              <div className="overflow-x-auto">
                <table className="w-full text-[13px]">
                  <thead>
                    <tr className="text-left text-[12px] text-muted">
                      <th className="px-4 py-2 font-medium">เริ่ม</th>
                      <th className="px-3 py-2 font-medium">ผล</th>
                      <th className="px-3 py-2 font-medium">ใช้เวลา</th>
                      <th className="px-3 py-2 text-right font-medium">ขนาด</th>
                      <th className="px-3 py-2 font-medium">Snapshot</th>
                      <th className="px-3 py-2 font-medium">ข้อผิดพลาด</th>
                      {canRestore ? <th className="px-4 py-2" /> : null}
                    </tr>
                  </thead>
                  <tbody>
                    {(d?.runs ?? []).map((run) => (
                      <tr key={run.id} className="border-t border-border">
                        <td className="px-4 py-2.5 whitespace-nowrap">{formatDateTime(run.startedAt)}</td>
                        <td className="px-3 py-2.5">{run.ok ? <StatusBadge tone="success" label="สำเร็จ" /> : <StatusBadge tone="destructive" label="ล้มเหลว" />}</td>
                        <td className="num px-3 py-2.5">{formatDuration(run.finishedAt - run.startedAt)}</td>
                        <td className="num px-3 py-2.5 text-right">{run.ok ? formatBytes(run.sizeBytes) : "–"}</td>
                        <td className="px-3 py-2.5">
                          <Mono>{run.snapshotId ? run.snapshotId.slice(0, 12) : "–"}</Mono>
                        </td>
                        <td className="max-w-64 truncate px-3 py-2.5 text-muted">{run.error || "–"}</td>
                        {canRestore ? (
                          <td className="px-4 py-2.5 text-right">
                            <Button size="sm" variant="ghost" disabled={!run.ok || !run.snapshotId || !restoreNow} onClick={() => ask(run)}>
                              <LifeBuoy /> ขอกู้คืน
                            </Button>
                          </td>
                        ) : null}
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </Panel>
          <Panel>
            <PanelHeader title="การกู้คืน" />
            <div className="grid gap-2 p-4 text-[13px] text-muted">
              <p>การกู้คืนเขียนทับฐานข้อมูล production จึงทำจากเซิร์ฟเวอร์เท่านั้น ตามขั้นตอนใน docs/admin/ADMIN_DEPLOYMENT.md หัวข้อ Restore</p>
              <p>ปุ่ม “ขอกู้คืน” บันทึกเหตุผลและ snapshot ที่เลือกลง Audit log และแจ้งทีม เพื่อให้มีหลักฐานว่าใครอนุมัติ</p>
            </div>
          </Panel>
        </div>
      )}
      {confirm.dialog}
    </>
  );
}
