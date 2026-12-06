"use client";

import { useInfiniteQuery } from "@tanstack/react-query";
import { CheckCheck, Megaphone } from "lucide-react";
import Link from "next/link";
import { useForm } from "react-hook-form";
import { zodResolver } from "@hookform/resolvers/zod";
import { z } from "zod";
import { useState } from "react";
import { Empty, PageHeader, QueryError } from "@/components/page";
import { StatusBadge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Field, Input, Select, Textarea } from "@/components/ui/field";
import { Dialog, DialogContent, Tabs, TabsList } from "@/components/ui/overlay";
import { Panel } from "@/components/ui/panel";
import type { Notification } from "@/features/types";
import { api } from "@/lib/api";
import { formatDateTime, formatRelative } from "@/lib/format";
import { useAction } from "@/lib/mutate";
import { can } from "@/lib/perms";
import { keys } from "@/lib/realtime/handlers";
import { cn } from "@/lib/utils";
import { useMe } from "@/providers/app-providers";

const SEVERITY = { info: { tone: "neutral", label: "ข้อมูล" }, warning: { tone: "warning", label: "เตือน" }, critical: { tone: "destructive", label: "วิกฤต" } } as const;

/** Where a notification's resource lives in the console. */
function linkFor(n: Notification): string | null {
  switch (n.resourceType) {
    case "job_kind":
      return `/jobs?kind=${encodeURIComponent(n.resourceId)}&state=failed`;
    case "service":
      return "/monitoring";
    case "backup":
      return "/backups";
    case "storage":
      return "/storage";
    default:
      return null;
  }
}

const announceSchema = z.object({
  audience: z.enum(["staff", "desktop"]),
  kind: z.enum(["maintenance", "update", "announcement"]),
  severity: z.enum(["info", "warning", "critical"]),
  title: z.string().trim().min(1, "ใส่หัวข้อ").max(120, "ไม่เกิน 120 ตัวอักษร"),
  body: z.string().max(2000, "ไม่เกิน 2000 ตัวอักษร"),
});
type Announce = z.infer<typeof announceSchema>;

function AnnounceDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (v: boolean) => void }) {
  const form = useForm<Announce>({ resolver: zodResolver(announceSchema), defaultValues: { audience: "staff", kind: "announcement", severity: "info", title: "", body: "" } });
  const send = useAction(({ audience, ...fields }: Announce) => api("v1/admin/notifications", {
    method: "POST",
    body: { ...fields, desktop: audience === "desktop" },
  }), { success: "ส่งประกาศแล้ว", invalidate: [keys.notifications] });
  const e = form.formState.errors;
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent title="ส่งประกาศ" description="เลือกผู้รับก่อนส่งประกาศ">
        <form className="grid gap-4" onSubmit={form.handleSubmit((v) => send.mutate(v, { onSuccess: () => (form.reset(), onOpenChange(false)) }))}>
          <Field label="ผู้รับ" htmlFor="announcement-audience">
            <Select id="announcement-audience" {...form.register("audience")}>
              <option value="staff">ทีมผู้ดูแล</option>
              <option value="desktop">ทีมผู้ดูแลและผู้ใช้แอปเดสก์ท็อปทุกคน</option>
            </Select>
          </Field>
          <div className="grid grid-cols-2 gap-3">
            <Field label="ประเภท" htmlFor="kind">
              <Select id="kind" {...form.register("kind")}>
                <option value="announcement">ประกาศ</option>
                <option value="maintenance">ปิดปรับปรุง</option>
                <option value="update">อัปเดตแอป</option>
              </Select>
            </Field>
            <Field label="ระดับ" htmlFor="severity">
              <Select id="severity" {...form.register("severity")}>
                <option value="info">ข้อมูล</option>
                <option value="warning">เตือน</option>
                <option value="critical">วิกฤต</option>
              </Select>
            </Field>
          </div>
          <Field label="หัวข้อ" htmlFor="title" error={e.title?.message}>
            <Input id="title" aria-invalid={!!e.title} {...form.register("title")} />
          </Field>
          <Field label="รายละเอียด" htmlFor="body" error={e.body?.message}>
            <Textarea id="body" {...form.register("body")} />
          </Field>
          <div className="flex justify-end gap-2">
            <Button onClick={() => onOpenChange(false)}>ยกเลิก</Button>
            <Button type="submit" variant="primary" loading={send.isPending}>
              ส่งประกาศ
            </Button>
          </div>
        </form>
      </DialogContent>
    </Dialog>
  );
}

export default function NotificationsPage() {
  const me = useMe();
  const [tab, setTab] = useState("all");
  const [announce, setAnnounce] = useState(false);
  const list = useInfiniteQuery({
    queryKey: [...keys.notifications, "list", tab],
    initialPageParam: 0,
    queryFn: ({ pageParam }) => api<{ notifications: Notification[]; unread: number }>(`v1/admin/notifications?limit=50${tab === "unread" ? "&unread=true" : ""}${pageParam ? `&before=${pageParam}` : ""}`),
    getNextPageParam: (last) => (last.notifications.length === 50 ? last.notifications[last.notifications.length - 1]!.createdAt : undefined),
  });
  const items = list.data?.pages.flatMap((p) => p.notifications) ?? [];
  const unread = list.data?.pages[0]?.unread ?? 0;
  const markAll = useAction(() => api("v1/admin/notifications/read", { method: "POST", body: { all: true } }), { success: "อ่านทั้งหมดแล้ว", invalidate: [keys.notifications] });
  const markOne = useAction((id: string) => api("v1/admin/notifications/read", { method: "POST", body: { ids: [id] } }), { success: "ทำเครื่องหมายว่าอ่านแล้ว", invalidate: [keys.notifications] });

  return (
    <>
      <PageHeader
        title="Notifications"
        description="แจ้งเตือนเมื่องานล้มเหลว บริการออฟไลน์ พื้นที่ใกล้เต็ม หรือ backup ไม่สำเร็จ ปรับเงื่อนไขได้ใน Settings"
        actions={
          <>
            <Button onClick={() => markAll.mutate(undefined)} disabled={!unread} loading={markAll.isPending}>
              <CheckCheck /> อ่านทั้งหมด
            </Button>
            {can(me, "notifications.manage") ? (
              <Button variant="primary" onClick={() => setAnnounce(true)}>
                <Megaphone /> ส่งประกาศ
              </Button>
            ) : null}
          </>
        }
      />
      <Panel>
        <Tabs value={tab} onValueChange={setTab}>
          <div className="px-4">
            <TabsList items={[{ value: "all", label: "ทั้งหมด" }, { value: "unread", label: "ยังไม่อ่าน", count: unread }]} />
          </div>
        </Tabs>
        {list.error ? (
          <QueryError error={list.error} retry={() => void list.refetch()} />
        ) : !list.isPending && items.length === 0 ? (
          <Empty title={tab === "unread" ? "อ่านครบทุกรายการแล้ว" : "ยังไม่มีการแจ้งเตือน"} />
        ) : (
          <ul className="divide-y divide-border">
            {items.map((n) => {
              const href = linkFor(n);
              return (
                <li key={n.id} className={cn("flex flex-wrap items-start gap-3 px-4 py-3.5", !n.readAt && "bg-primary-soft/40")}>
                  <StatusBadge tone={SEVERITY[n.severity].tone} label={SEVERITY[n.severity].label} />
                  <div className="min-w-0 flex-1">
                    <p className="text-[13px] font-medium">{n.title}</p>
                    {n.resourceType === "desktop_announcement" && <p className="text-xs text-subtle">ผู้ใช้แอปเดสก์ท็อป</p>}
                    {n.body ? <p className="mt-0.5 text-[13px] whitespace-pre-line text-muted">{n.body}</p> : null}
                    <p className="mt-1 text-[12px] text-subtle" title={formatDateTime(n.createdAt)}>
                      {formatRelative(n.createdAt)}
                    </p>
                  </div>
                  <div className="flex items-center gap-1">
                    {href ? (
                      <Link href={href} className="rounded-[var(--radius-control)] px-2.5 py-1.5 text-[13px] text-primary hover:bg-surface-2">
                        เปิด
                      </Link>
                    ) : null}
                    {!n.readAt ? (
                      <Button size="sm" variant="ghost" onClick={() => markOne.mutate(n.id)}>
                        อ่านแล้ว
                      </Button>
                    ) : null}
                  </div>
                </li>
              );
            })}
          </ul>
        )}
        {list.hasNextPage ? (
          <div className="border-t border-border p-3 text-center">
            <Button size="sm" onClick={() => void list.fetchNextPage()} loading={list.isFetchingNextPage}>
              โหลดเพิ่ม
            </Button>
          </div>
        ) : null}
      </Panel>
      <AnnounceDialog open={announce} onOpenChange={setAnnounce} />
    </>
  );
}
