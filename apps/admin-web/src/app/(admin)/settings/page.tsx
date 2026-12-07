"use client";

import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { ConfirmDialog } from "@/components/confirm";
import { PageHeader, QueryError } from "@/components/page";
import { BrandIcon } from "@/components/brand-icon";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Field, Input, Select, Textarea } from "@/components/ui/field";
import { Switch } from "@/components/ui/overlay";
import { Panel, PanelHeader, Skeleton } from "@/components/ui/panel";
import type { SettingsResponse } from "@/features/types";
import { api } from "@/lib/api";
import { formatBytes } from "@/lib/format";
import { useAction } from "@/lib/mutate";
import { can } from "@/lib/perms";
import { keys } from "@/lib/realtime/handlers";
import { useMe } from "@/providers/app-providers";

type Groups = SettingsResponse["settings"];
type Key = keyof Groups;

const GiB = 1024 ** 3;

/** One settings group: edit locally, save with a reason (audited, before/after recorded). */
function Group<K extends Key>({ name, title, description, value, editable, children }: { name: K; title: string; description: string; value: Groups[K]; editable: boolean; children: (draft: Groups[K], set: (patch: Partial<Groups[K]>) => void) => React.ReactNode }) {
  const [draft, setDraft] = useState<Groups[K]>(value);
  const [confirm, setConfirm] = useState(false);
  const dirty = JSON.stringify(draft) !== JSON.stringify(value);
  const save = useAction((reason: string) => api(`v1/admin/settings/${name}`, { method: "PUT", body: { value: draft, reason } }), { success: `บันทึก ${title} แล้ว`, invalidate: [keys.settings, keys.system, keys.me, keys.releases] });
  return (
    <Panel>
      <PanelHeader
        title={title}
        description={description}
        actions={
          editable ? (
            <>
              {dirty ? (
                <Button size="sm" variant="ghost" onClick={() => setDraft(value)}>
                  ยกเลิก
                </Button>
              ) : null}
              <Button size="sm" variant="primary" disabled={!dirty} onClick={() => setConfirm(true)}>
                บันทึก
              </Button>
            </>
          ) : null
        }
      />
      <fieldset disabled={!editable} className="grid gap-4 p-4">
        {children(draft, (patch) => setDraft((d) => ({ ...d, ...patch })))}
      </fieldset>
      <ConfirmDialog open={confirm} onOpenChange={setConfirm} options={{ title: `บันทึก ${title}`, description: "ค่าก่อนและหลังแก้ไขจะถูกบันทึกใน Audit log", confirmLabel: "บันทึก", reason: true }} onConfirm={(reason) => save.mutateAsync(reason).then(() => undefined)} />
    </Panel>
  );
}

function Toggle({ id, label, description, checked, onChange }: { id: string; label: string; description?: string; checked: boolean; onChange: (v: boolean) => void }) {
  return (
    <div className="flex items-start justify-between gap-4">
      <label htmlFor={id} className="min-w-0">
        <span className="block text-[13px] font-medium">{label}</span>
        {description ? <span className="block text-[13px] text-muted">{description}</span> : null}
      </label>
      <Switch id={id} label={label} checked={checked} onCheckedChange={onChange} />
    </div>
  );
}

function Fact({ label, value }: { label: string; value: React.ReactNode }) {
  return (
    <div className="flex items-center justify-between gap-4 border-t border-border py-2.5 text-[13px] first:border-t-0">
      <dt className="text-muted">{label}</dt>
      <dd className="text-right">{value}</dd>
    </div>
  );
}

const onOff = (v: boolean) => (v ? <Badge tone="success">เปิด</Badge> : <Badge>ปิด</Badge>);

function DiscordPanel({ configured, source, editable }: { configured: boolean; source: "admin" | "env" | null; editable: boolean }) {
  const [url, setUrl] = useState("");
  const save = useAction((value: string) => api("v1/admin/notifications/discord", { method: "PUT", body: { url: value } }), {
    success: "บันทึก Discord แล้ว (ส่งข้อความทดสอบไปให้แล้ว)",
    invalidate: [keys.settings],
  });
  const remove = useAction(() => api("v1/admin/notifications/discord", { method: "PUT", body: { url: "" } }), { success: "ลบ webhook แล้ว", invalidate: [keys.settings] });
  const test = useAction(() => api("v1/admin/notifications/discord/test", { method: "POST" }), { success: "ส่งข้อความทดสอบไป Discord แล้ว" });
  return (
    <Panel>
      <PanelHeader
        title={
          <span className="flex items-center gap-2">
            <BrandIcon brand="discord" />
            Discord
          </span>
        }
        description={configured ? (source === "env" ? "ใช้ webhook จาก env บนเซิร์ฟเวอร์ (ตั้งค่าใหม่จากที่นี่เพื่อแทนที่ได้)" : "เชื่อมแล้ว webhook ถูกเข้ารหัสเก็บบนเซิร์ฟเวอร์ และไม่แสดงกลับมา") : "ยังไม่ได้เชื่อม"}
      />
      {editable ? (
        <form
        className="grid gap-3 p-4"
        onSubmit={(e) => {
          e.preventDefault();
          save.mutate(url.trim(), { onSuccess: () => setUrl("") });
        }}
      >
        <Field label="Webhook URL" htmlFor="discord-url" hint="Discord: ตั้งค่าช่อง → Integrations → Webhooks → Copy Webhook URL">
          <Input id="discord-url" type="password" autoComplete="off" placeholder={configured ? "ตั้งไว้แล้ว วางใหม่เพื่อเปลี่ยน" : "https://discord.com/api/webhooks/..."} value={url} onChange={(e) => setUrl(e.target.value)} disabled={!editable} />
        </Field>
        <div className="flex flex-wrap justify-end gap-2">
          {configured && source === "admin" ? (
            <Button type="button" variant="ghost" disabled={!editable} loading={remove.isPending} onClick={() => remove.mutate()}>
              ลบ webhook
            </Button>
          ) : null}
          <Button type="button" disabled={!editable || !configured} loading={test.isPending} onClick={() => test.mutate()}>
            ส่งข้อความทดสอบ
          </Button>
          <Button type="submit" variant="primary" disabled={!editable || !url.trim()} loading={save.isPending}>
            บันทึก
          </Button>
        </div>
        </form>
      ) : null}
    </Panel>
  );
}

export default function SettingsPage() {
  const me = useMe();
  const q = useQuery({ queryKey: keys.settings, queryFn: () => api<SettingsResponse>("v1/admin/settings") });
  const editable = can(me, "settings.write");
  if (q.error)
    return (
      <>
        <PageHeader title="Settings" />
        <Panel>
          <QueryError error={q.error} retry={() => void q.refetch()} />
        </Panel>
      </>
    );
  if (!q.data)
    return (
      <>
        <PageHeader title="Settings" />
        <Skeleton className="h-64" />
      </>
    );
  const { settings: s, server } = q.data;
  // Remount groups when server values change, so drafts reset to the saved state.
  const v = (k: Key) => JSON.stringify(s[k]);

  return (
    <>
      <PageHeader title="Settings" description={editable ? "ค่าที่แก้ได้จากเว็บเท่านั้น ความลับและตัวแปรแวดล้อม (env) ตั้งบนเซิร์ฟเวอร์ และไม่แสดงที่นี่" : "บทบาทของคุณดูได้อย่างเดียว"} />
      <div className="grid gap-6 xl:grid-cols-2">
        <Group key={v("maintenance")} name="maintenance" title="ปิดปรับปรุง" description="พักการเล่นและดาวน์โหลดใหม่จากคลาวด์ พร้อมแสดงข้อความในแอปเดสก์ท็อป" value={s.maintenance} editable={editable}>
          {(d, set) => (
            <>
              <Toggle id="mnt" label="เปิดโหมดปิดปรับปรุง" checked={d.enabled} onChange={(enabled) => set({ enabled })} />
              <Field label="ข้อความถึงผู้ใช้" htmlFor="mnt-msg" hint="ไม่เกิน 280 ตัวอักษร">
                <Textarea id="mnt-msg" maxLength={280} value={d.message} onChange={(e) => set({ message: e.target.value })} />
              </Field>
            </>
          )}
        </Group>

        <Group key={v("flags")} name="flags" title="Feature flags" description="เปิดเฉพาะ module ที่มี backend รองรับจริง" value={s.flags} editable={editable}>
          {(d, set) => (
            <>
              <Toggle id="f-plugins" label="Plugins catalog" description="แคตตาล็อก VST/AU/CLAP (ไม่มีระบบรัน plugin บนเซิร์ฟเวอร์)" checked={d.plugins} onChange={(plugins) => set({ plugins })} />
              <Toggle id="f-analytics" label="Analytics" checked={d.analytics} onChange={(analytics) => set({ analytics })} />
              <Toggle id="f-releases" label="Desktop releases" checked={d.releases} onChange={(releases) => set({ releases })} />
              <Toggle id="f-backups" label="Backup & Recovery" checked={d.backups} onChange={(backups) => set({ backups })} />
              <p className="text-[13px] text-muted">Billing เปิดปิดด้วย ENABLE_BILLING บนเซิร์ฟเวอร์เท่านั้น ตอนนี้ {server.billing.enabled ? "เปิดอยู่" : "ปิดอยู่"}</p>
            </>
          )}
        </Group>

        <Group key={v("notifications")} name="notifications" title="กฎการแจ้งเตือน" description="เงื่อนไขที่สร้างการแจ้งเตือนอัตโนมัติ" value={s.notifications} editable={editable}>
          {(d, set) => (
            <>
              <Toggle id="n-jobs" label="งานล้มเหลว" checked={d.failedJobs} onChange={(failedJobs) => set({ failedJobs })} />
              <Toggle id="n-svc" label="บริการออฟไลน์" description="ไม่มี heartbeat เกิน 2 นาที" checked={d.serviceDown} onChange={(serviceDown) => set({ serviceDown })} />
              <Toggle id="n-bk" label="Backup ล้มเหลว" checked={d.backupFailures} onChange={(backupFailures) => set({ backupFailures })} />
              <Toggle id="n-discord" label="ส่งไป Discord" description={server.discord?.configured ? "ส่งการแจ้งเตือนทุกอันไปที่ webhook ที่ตั้งไว้ด้านล่าง" : "ตั้ง webhook ในส่วน Discord ก่อน"} checked={d.discord} onChange={(discord) => set({ discord })} />
              <Field label="เตือนเมื่อพื้นที่ใช้ไปถึง (%)" htmlFor="n-storage" hint="50–99 เทียบกับโควตาในส่วนพื้นที่จัดเก็บ">
                <Input id="n-storage" type="number" min={50} max={99} value={d.storageWarningPercent} onChange={(e) => set({ storageWarningPercent: Number(e.target.value) })} className="w-28" />
              </Field>
            </>
          )}
        </Group>

        <Group key={v("storage")} name="storage" title="พื้นที่จัดเก็บ" description="Cloudflare R2 ไม่มี API บอกความจุ จึงใช้โควตาที่ตั้งเองนี้ในการเตือน" value={s.storage} editable={editable}>
          {(d, set) => (
            <Field label="โควตา (GiB)" htmlFor="quota" hint={d.quotaBytes ? `= ${formatBytes(d.quotaBytes)}` : "0 = ไม่ตั้งโควตา (ไม่เตือน)"}>
              <Input id="quota" type="number" min={0} step={1} value={Math.round(d.quotaBytes / GiB)} onChange={(e) => set({ quotaBytes: Math.max(0, Math.round(Number(e.target.value))) * GiB })} className="w-40" />
            </Field>
          )}
        </Group>

        <Group key={v("updates")} name="updates" title="อัปเดตแอป" description="ช่องทางเริ่มต้นที่แสดงในหน้า Releases" value={s.updates} editable={editable}>
          {(d, set) => (
            <Field label="ช่องทางเริ่มต้น" htmlFor="channel">
              <Select id="channel" value={d.defaultChannel} onChange={(e) => set({ defaultChannel: e.target.value as "stable" | "beta" })} className="w-40">
                <option value="stable">Stable</option>
                <option value="beta">Beta</option>
              </Select>
            </Field>
          )}
        </Group>

        <Group key={v("branding")} name="branding" title="แบรนด์" description="ชื่อและสีหลักที่ใช้ใน Admin Web และแอปเดสก์ท็อป" value={s.branding} editable={editable}>
          {(d, set) => (
            <>
              <Field label="ชื่อผลิตภัณฑ์" htmlFor="b-name">
                <Input id="b-name" maxLength={60} value={d.productName} onChange={(e) => set({ productName: e.target.value })} />
              </Field>
              <Field label="สีหลัก" htmlFor="b-accent" hint="รูปแบบ #RRGGBB">
                <span className="flex items-center gap-2">
                  <input id="b-accent-picker" type="color" aria-label="เลือกสี" value={/^#[0-9a-f]{6}$/i.test(d.accent) ? d.accent : "#635bff"} onChange={(e) => set({ accent: e.target.value.toUpperCase() })} disabled={!editable} className="h-9 w-12 cursor-pointer rounded-[var(--radius-control)] border border-border bg-surface" />
                  <Input id="b-accent" maxLength={7} value={d.accent} onChange={(e) => set({ accent: e.target.value })} className="w-32 font-mono" />
                </span>
              </Field>
            </>
          )}
        </Group>

        <DiscordPanel configured={!!server.discord?.configured} source={server.discord?.source ?? null} editable={editable} />

        <Group key={v("general")} name="general" title="ทั่วไป" description="ชื่อและช่องทางติดต่อ" value={s.general} editable={editable}>
          {(d, set) => (
            <>
              <Field label="ชื่อเว็บไซต์" htmlFor="site">
                <Input id="site" maxLength={280} value={d.siteName} onChange={(e) => set({ siteName: e.target.value })} />
              </Field>
              <Field label="อีเมลฝ่ายช่วยเหลือ" htmlFor="support">
                <Input id="support" type="email" maxLength={280} value={d.supportEmail} onChange={(e) => set({ supportEmail: e.target.value })} />
              </Field>
            </>
          )}
        </Group>

        <Panel className="xl:col-span-2">
          <PanelHeader title="การตั้งค่าเซิร์ฟเวอร์" description="อ่านอย่างเดียว เปลี่ยนได้จาก env บนเซิร์ฟเวอร์แล้ว deploy ใหม่" />
          <dl className="grid gap-x-10 px-4 py-2 md:grid-cols-2">
            <div>
              <Fact label="ผู้ให้บริการเข้าสู่ระบบ" value={server.authentication.provider} />
              <Fact label="เข้าสู่ระบบ Admin Web" value={onOff(server.authentication.adminWebSignIn)} />
              <Fact label="เปิดสมัครสาธารณะ" value={onOff(server.authentication.publicSignUp)} />
              <Fact label="อายุ access token" value={`${server.authentication.accessTokenSeconds / 60} นาที`} />
              <Fact label="อายุเซสชัน Admin Web" value={`${server.authentication.adminSessionHours} ชั่วโมง`} />
            </div>
            <div>
              <Fact label="Full stream" value={onOff(server.streaming.fullStream)} />
              <Fact label="Instant previews (CDN)" value={onOff(server.streaming.previews)} />
              <Fact label="R2 originals" value={onOff(server.storage.originals)} />
              <Fact label="Realtime" value={`${server.realtime.transport.toUpperCase()} · replay ${server.realtime.replayDays} วัน`} />
              <Fact label="Billing" value={server.billing.enabled ? `เปิด (${server.billing.mode})` : "ปิด"} />
            </div>
          </dl>
        </Panel>
      </div>
    </>
  );
}
