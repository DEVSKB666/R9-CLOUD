"use client";

import { useQuery } from "@tanstack/react-query";
import { zodResolver } from "@hookform/resolvers/zod";
import { Plus, Upload } from "lucide-react";
import Link from "next/link";
import { useState } from "react";
import { useForm } from "react-hook-form";
import { z } from "zod";
import { Empty, Mono, PageHeader, QueryError } from "@/components/page";
import { Badge, StatusBadge, type Tone } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Field, Input, Select, Textarea } from "@/components/ui/field";
import { Dialog, DialogContent } from "@/components/ui/overlay";
import { Panel, PanelHeader, Skeleton } from "@/components/ui/panel";
import type { Plugin } from "@/features/types";
import { api, ApiError } from "@/lib/api";
import { formatBytes, formatRelative } from "@/lib/format";
import { useAction } from "@/lib/mutate";
import { can } from "@/lib/perms";
import { keys } from "@/lib/realtime/handlers";
import { useMe } from "@/providers/app-providers";

const COMPAT: Record<string, { tone: Tone; label: string }> = {
  untested: { tone: "neutral", label: "ยังไม่ทดสอบ" },
  compatible: { tone: "success", label: "ใช้งานได้" },
  issues: { tone: "warning", label: "มีปัญหาบางส่วน" },
  incompatible: { tone: "destructive", label: "ใช้ไม่ได้" },
};
const FORMAT: Record<string, string> = { vst2: "VST2", vst3: "VST3", au: "AU", clap: "CLAP" };

const pluginSchema = z.object({
  name: z.string().trim().min(1, "ใส่ชื่อ").max(120),
  vendor: z.string().max(120),
  description: z.string().max(2000),
  status: z.enum(["draft", "published", "archived"]),
  reason: z.string().trim().min(8, "อย่างน้อย 8 ตัวอักษร").max(500),
});

function PluginDialog({ plugin, open, onOpenChange }: { plugin: Plugin | null; open: boolean; onOpenChange: (v: boolean) => void }) {
  const form = useForm<z.infer<typeof pluginSchema>>({
    resolver: zodResolver(pluginSchema),
    values: { name: plugin?.name ?? "", vendor: plugin?.vendor ?? "", description: plugin?.description ?? "", status: plugin?.status ?? "draft", reason: "" },
  });
  const save = useAction((v: z.infer<typeof pluginSchema>) => api(`v1/admin/plugins/${plugin?.id ?? crypto.randomUUID()}`, { method: "PUT", body: v }), { success: "บันทึก plugin แล้ว", invalidate: [keys.plugins] });
  const e = form.formState.errors;
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent title={plugin ? `แก้ไข ${plugin.name}` : "เพิ่ม plugin"} wide>
        <form className="grid gap-4" onSubmit={form.handleSubmit((v) => save.mutate(v, { onSuccess: () => onOpenChange(false) }))}>
          <div className="grid gap-4 sm:grid-cols-2">
            <Field label="ชื่อ" htmlFor="p-name" error={e.name?.message}>
              <Input id="p-name" {...form.register("name")} />
            </Field>
            <Field label="ผู้พัฒนา" htmlFor="p-vendor">
              <Input id="p-vendor" {...form.register("vendor")} />
            </Field>
          </div>
          <Field label="คำอธิบาย" htmlFor="p-desc">
            <Textarea id="p-desc" {...form.register("description")} />
          </Field>
          <Field label="สถานะ" htmlFor="p-status">
            <Select id="p-status" {...form.register("status")} className="w-48">
              <option value="draft">Draft</option>
              <option value="published">Published</option>
              <option value="archived">Archived</option>
            </Select>
          </Field>
          <Field label="เหตุผล" htmlFor="p-reason" error={e.reason?.message} hint="บันทึกลง Audit log">
            <Input id="p-reason" {...form.register("reason")} />
          </Field>
          <div className="flex justify-end gap-2">
            <Button onClick={() => onOpenChange(false)}>ยกเลิก</Button>
            <Button type="submit" variant="primary" loading={save.isPending}>
              บันทึก
            </Button>
          </div>
        </form>
      </DialogContent>
    </Dialog>
  );
}

const versionSchema = z
  .object({
    version: z.string().regex(/^[A-Za-z0-9.+-]{1,40}$/, "เช่น 1.2.0"),
    format: z.enum(["vst2", "vst3", "au", "clap"]),
    os: z.enum(["windows", "macos"]),
    arch: z.enum(["x64", "arm64", "universal"]),
    compatStatus: z.enum(["untested", "compatible", "issues", "incompatible"]),
    notes: z.string().max(2000),
    reason: z.string().trim().min(8, "อย่างน้อย 8 ตัวอักษร").max(500),
  })
  .refine((v) => v.format !== "au" || v.os === "macos", { message: "AU ใช้ได้บน macOS เท่านั้น", path: ["format"] });

async function sha256(file: File): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", await file.arrayBuffer());
  return Array.from(new Uint8Array(digest), (b) => b.toString(16).padStart(2, "0")).join("");
}

function VersionDialog({ plugin, onOpenChange }: { plugin: Plugin | null; onOpenChange: (v: boolean) => void }) {
  const [file, setFile] = useState<File | null>(null);
  const [progress, setProgress] = useState<string | null>(null);
  const form = useForm<z.infer<typeof versionSchema>>({ resolver: zodResolver(versionSchema), defaultValues: { version: "", format: "vst3", os: "windows", arch: "x64", compatStatus: "untested", notes: "", reason: "" } });
  const add = useAction(
    async (v: z.infer<typeof versionSchema>) => {
      if (!plugin) throw new Error("ไม่พบ plugin");
      setProgress(file ? "กำลังคำนวณ checksum…" : null);
      const meta = file ? { bytes: file.size, sha256: await sha256(file) } : {};
      setProgress(file ? "กำลังบันทึกเวอร์ชัน…" : null);
      const created = await api<{ id: string; uploadUrl: string | null }>(`v1/admin/plugins/${plugin.id}/versions`, { method: "POST", body: { ...v, ...meta } });
      if (file && created.uploadUrl) {
        setProgress("กำลังอัปโหลดไป R2…");
        const put = await fetch(created.uploadUrl, { method: "PUT", body: file });
        if (!put.ok) throw new ApiError(put.status, "UPLOAD_FAILED", "อัปโหลดไฟล์ไม่สำเร็จ เวอร์ชันถูกบันทึกแล้วแต่ไม่มีไฟล์");
      }
      return created;
    },
    { success: (r) => (r.uploadUrl || !file ? "เพิ่มเวอร์ชันแล้ว" : "เพิ่มเวอร์ชันแล้ว (R2 ยังไม่ได้ตั้งค่า ไฟล์ไม่ได้อัปโหลด)"), invalidate: [keys.plugins] },
  );
  const e = form.formState.errors;
  return (
    <Dialog open={!!plugin} onOpenChange={onOpenChange}>
      <DialogContent title={`เพิ่มเวอร์ชัน ${plugin?.name ?? ""}`} wide>
        <form className="grid gap-4" onSubmit={form.handleSubmit((v) => add.mutate(v, { onSuccess: () => onOpenChange(false), onSettled: () => setProgress(null) }))}>
          <div className="grid gap-4 sm:grid-cols-4">
            <Field label="เวอร์ชัน" htmlFor="v-version" error={e.version?.message}>
              <Input id="v-version" {...form.register("version")} />
            </Field>
            <Field label="รูปแบบ" htmlFor="v-format" error={e.format?.message}>
              <Select id="v-format" {...form.register("format")}>
                {Object.entries(FORMAT).map(([k, l]) => (
                  <option key={k} value={k}>
                    {l}
                  </option>
                ))}
              </Select>
            </Field>
            <Field label="ระบบปฏิบัติการ" htmlFor="v-os">
              <Select id="v-os" {...form.register("os")}>
                <option value="windows">Windows</option>
                <option value="macos">macOS</option>
              </Select>
            </Field>
            <Field label="สถาปัตยกรรม" htmlFor="v-arch">
              <Select id="v-arch" {...form.register("arch")}>
                <option value="x64">x64</option>
                <option value="arm64">arm64</option>
                <option value="universal">Universal</option>
              </Select>
            </Field>
          </div>
          <Field label="ความเข้ากันได้" htmlFor="v-compat">
            <Select id="v-compat" {...form.register("compatStatus")} className="w-56">
              {Object.entries(COMPAT).map(([k, c]) => (
                <option key={k} value={k}>
                  {c.label}
                </option>
              ))}
            </Select>
          </Field>
          <Field label="ไฟล์ (.zip)" htmlFor="v-file" hint="อัปโหลดตรงไป Cloudflare R2 ผ่านลิงก์ชั่วคราว ไม่ผ่านเซิร์ฟเวอร์ API">
            <Input id="v-file" type="file" accept=".zip,application/zip" className="pt-1.5" onChange={(ev) => setFile(ev.target.files?.[0] ?? null)} />
          </Field>
          <Field label="หมายเหตุ" htmlFor="v-notes">
            <Textarea id="v-notes" {...form.register("notes")} />
          </Field>
          <Field label="เหตุผล" htmlFor="v-reason" error={e.reason?.message}>
            <Input id="v-reason" {...form.register("reason")} />
          </Field>
          {progress ? <p className="text-[13px] text-muted" role="status">{progress}</p> : null}
          <div className="flex justify-end gap-2">
            <Button onClick={() => onOpenChange(false)}>ยกเลิก</Button>
            <Button type="submit" variant="primary" loading={add.isPending}>
              <Upload /> เพิ่มเวอร์ชัน
            </Button>
          </div>
        </form>
      </DialogContent>
    </Dialog>
  );
}

export default function PluginsPage() {
  const me = useMe();
  const q = useQuery({ queryKey: keys.plugins, queryFn: () => api<{ plugins: Plugin[] }>("v1/admin/plugins") });
  const [editing, setEditing] = useState<Plugin | null | undefined>(undefined);
  const [versionFor, setVersionFor] = useState<Plugin | null>(null);
  const write = can(me, "catalog.write");
  const disabled = q.error instanceof ApiError && q.error.notFound;

  return (
    <>
      <PageHeader
        title="Plugins"
        description="แคตตาล็อก VST2 / VST3 / AU / CLAP พร้อมเวอร์ชันและสถานะความเข้ากันได้ ไม่มีระบบรัน plugin บนเซิร์ฟเวอร์"
        actions={
          write && !disabled ? (
            <Button variant="primary" onClick={() => setEditing(null)}>
              <Plus /> เพิ่ม plugin
            </Button>
          ) : null
        }
      />
      {disabled ? (
        <Panel>
          <Empty title="Plugins ปิดอยู่" action={can(me, "settings.write") ? <Link href="/settings" className="text-[13px] text-primary hover:underline">เปิดใน Settings &gt; Feature flags</Link> : undefined}>
            เปิด feature flag “Plugins catalog” เพื่อเริ่มจัดการแคตตาล็อก
          </Empty>
        </Panel>
      ) : q.error ? (
        <Panel>
          <QueryError error={q.error} retry={() => void q.refetch()} />
        </Panel>
      ) : !q.data ? (
        <Skeleton className="h-48" />
      ) : q.data.plugins.length === 0 ? (
        <Panel>
          <Empty title="ยังไม่มี plugin">เพิ่ม plugin แรก แล้วเพิ่มเวอร์ชันสำหรับแต่ละระบบปฏิบัติการ</Empty>
        </Panel>
      ) : (
        <div className="grid gap-6">
          {q.data.plugins.map((p) => (
            <Panel key={p.id}>
              <PanelHeader
                title={
                  <span className="flex items-center gap-2">
                    {p.name}
                    <Badge tone={p.status === "published" ? "success" : "neutral"}>{p.status}</Badge>
                  </span>
                }
                description={[p.vendor, `แก้ไข ${formatRelative(p.updatedAt)}`].filter(Boolean).join(" · ")}
                actions={
                  write ? (
                    <>
                      <Button size="sm" variant="ghost" onClick={() => setEditing(p)}>
                        แก้ไข
                      </Button>
                      <Button size="sm" onClick={() => setVersionFor(p)}>
                        <Plus /> เวอร์ชัน
                      </Button>
                    </>
                  ) : null
                }
              />
              {p.description ? <p className="border-b border-border px-4 py-3 text-[13px] text-muted">{p.description}</p> : null}
              {p.versions.length === 0 ? (
                <p className="px-4 py-6 text-[13px] text-muted">ยังไม่มีเวอร์ชัน</p>
              ) : (
                <div className="overflow-x-auto">
                  <table className="w-full text-[13px]">
                    <thead>
                      <tr className="text-left text-[12px] text-muted">
                        <th className="px-4 py-2 font-medium">เวอร์ชัน</th>
                        <th className="px-3 py-2 font-medium">รูปแบบ</th>
                        <th className="px-3 py-2 font-medium">แพลตฟอร์ม</th>
                        <th className="px-3 py-2 font-medium">ความเข้ากันได้</th>
                        <th className="px-3 py-2 text-right font-medium">ขนาด</th>
                        <th className="px-4 py-2 font-medium">SHA-256</th>
                      </tr>
                    </thead>
                    <tbody>
                      {p.versions.map((v) => (
                        <tr key={v.id} className="border-t border-border">
                          <td className="num px-4 py-2">{v.version}</td>
                          <td className="px-3 py-2">{FORMAT[v.format]}</td>
                          <td className="px-3 py-2">
                            {v.os === "macos" ? "macOS" : "Windows"} {v.arch}
                          </td>
                          <td className="px-3 py-2">
                            <StatusBadge {...COMPAT[v.compatStatus]!} />
                          </td>
                          <td className="num px-3 py-2 text-right">{v.stored ? formatBytes(v.bytes) : <span className="text-muted">ไม่มีไฟล์</span>}</td>
                          <td className="px-4 py-2">
                            <Mono>{v.sha256 ? `${v.sha256.slice(0, 12)}…` : "–"}</Mono>
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              )}
            </Panel>
          ))}
        </div>
      )}
      <PluginDialog plugin={editing ?? null} open={editing !== undefined} onOpenChange={(v) => !v && setEditing(undefined)} />
      <VersionDialog plugin={versionFor} onOpenChange={(v) => !v && setVersionFor(null)} />
    </>
  );
}
