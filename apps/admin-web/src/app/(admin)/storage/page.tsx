"use client";

import { BrandIcon, serviceBrand } from "@/components/brand-icon";
import { useQuery } from "@tanstack/react-query";
import Link from "next/link";
import { Meter } from "@/components/charts";
import { PageHeader, QueryError, Stat, StatRow } from "@/components/page";
import { Badge } from "@/components/ui/badge";
import { Panel, PanelHeader, Skeleton } from "@/components/ui/panel";
import type { LibraryIssueSummary, StorageSummary } from "@/features/types";
import { api } from "@/lib/api";
import { formatBytes, formatNumber } from "@/lib/format";
import { keys } from "@/lib/realtime/handlers";

export default function StoragePage() {
  const q = useQuery({ queryKey: keys.storage, queryFn: () => api<StorageSummary>("v1/admin/storage") });
  const issues = useQuery({ queryKey: [...keys.library, "issues", "summary"], queryFn: () => api<LibraryIssueSummary>("v1/admin/library/issues") });
  const d = q.data;
  return (
    <>
      <PageHeader title="Storage & CDN" description="ขนาดและจำนวนไฟล์จากฐานข้อมูล ไฟล์ต้นฉบับอยู่ใน Google Drive ส่วน preview และ cache อยู่ใน Cloudflare R2" />
      {q.error ? (
        <Panel>
          <QueryError error={q.error} retry={() => void q.refetch()} />
        </Panel>
      ) : !d ? (
        <Skeleton className="h-64" />
      ) : (
        <div className="grid gap-6">
          <StatRow>
            <Stat label="ใช้ไปทั้งหมด" value={formatBytes(d.usedBytes)} hint="ไฟล์ต้นฉบับใน catalog + listen cache" />
            <Stat label="โควตา" value={d.quotaBytes ? formatBytes(d.quotaBytes) : "ไม่ได้ตั้ง"} hint={<Link href="/settings" className="hover:text-fg">ตั้งได้ใน Settings</Link>} />
            <Stat label="ไฟล์ที่ไม่มีต้นฉบับ" value={formatNumber(issues.data?.missingSource)} tone={issues.data?.missingSource ? "warning" : undefined} hint={<Link href="/library?tab=issues" className="hover:text-fg">ดูใน Library health</Link>} loading={issues.isPending} />
            <Stat label="CDN" value="ไม่ทราบ" hint={d.cdnHealth.note} />
          </StatRow>
          {d.quotaBytes ? (
            <Panel className="p-4">
              <Meter label="ใช้ไปเทียบกับโควตา" used={d.usedBytes} total={d.quotaBytes} format={formatBytes} />
            </Panel>
          ) : null}
          <Panel>
            <PanelHeader title="ที่เก็บข้อมูล" />
            <div className="overflow-x-auto">
              <table className="w-full text-[13px]">
                <thead>
                  <tr className="text-left text-[12px] text-muted">
                    <th className="px-4 py-2 font-medium">ที่เก็บ</th>
                    <th className="px-3 py-2 font-medium">ใช้สำหรับ</th>
                    <th className="px-3 py-2 font-medium">การตั้งค่า</th>
                    <th className="px-3 py-2 text-right font-medium">ไฟล์</th>
                    <th className="px-4 py-2 text-right font-medium">ขนาด</th>
                  </tr>
                </thead>
                <tbody>
                  {d.providers.map((p) => (
                    <tr key={p.id} className="border-t border-border">
                      <td className="px-4 py-2.5">
                        <p className="flex items-center gap-2">
                          {serviceBrand(p.name) || serviceBrand(p.id) ? <BrandIcon brand={(serviceBrand(p.name) ?? serviceBrand(p.id))!} /> : null}
                          {p.name}
                        </p>
                        {p.bucket ? <p className="text-[12px] text-subtle">bucket {p.bucket}</p> : null}
                      </td>
                      <td className="px-3 py-2.5 text-muted">{p.role}</td>
                      <td className="px-3 py-2.5">{p.configured ? <Badge tone="success">ตั้งค่าแล้ว</Badge> : <Badge tone="warning">ยังไม่ได้ตั้งค่า</Badge>}</td>
                      <td className="num px-3 py-2.5 text-right">{formatNumber(p.objects)}</td>
                      <td className="num px-4 py-2.5 text-right">{p.bytes === null ? <span className="text-muted">ไม่ได้บันทึก</span> : formatBytes(p.bytes)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </Panel>
          <div className="grid gap-6 lg:grid-cols-2">
            <Panel>
              <PanelHeader title="ดิสก์ของเซิร์ฟเวอร์" />
              <div className="p-4">
                <Meter label="ดิสก์ข้อมูล (cache และ index)" used={d.localDisk?.usedBytes} total={d.localDisk?.totalBytes} format={formatBytes} warnAt={0.8} critAt={0.9} />
              </div>
            </Panel>
            <Panel>
              <PanelHeader title="Signed URL" description="อายุลิงก์ชั่วคราวที่เซิร์ฟเวอร์ออกให้" />
              <dl className="grid grid-cols-2 gap-3 p-4 text-[13px]">
                {Object.entries(d.signedUrlTtlSeconds).map(([k, v]) => (
                  <div key={k}>
                    <dt className="text-muted">{{ preview: "Preview", download: "ดาวน์โหลด", upload: "อัปโหลด", playbackGrant: "สิทธิ์เล่นเสียง" }[k] ?? k}</dt>
                    <dd className="num font-medium">{v} วินาที</dd>
                  </div>
                ))}
              </dl>
              <p className="border-t border-border px-4 py-3 text-[13px] text-muted">{d.orphanDetection.note}</p>
            </Panel>
          </div>
        </div>
      )}
    </>
  );
}
