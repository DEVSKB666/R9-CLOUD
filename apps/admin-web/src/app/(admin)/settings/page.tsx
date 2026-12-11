"use client";

import { useQuery } from "@tanstack/react-query";
import { Bell, Blocks, HardDrive, type LucideIcon, Palette, Rocket, Server, Sparkles } from "lucide-react";
import { Suspense } from "react";
import { PageHeader, QueryError } from "@/components/page";
import { useUrlState } from "@/components/range";
import { Field, Input, Select, Textarea } from "@/components/ui/field";
import { Panel, PanelHeader, Skeleton } from "@/components/ui/panel";
import { AiSection, type AiStatus, aiKeys } from "@/features/settings/ai-section";
import { CloudflareCard, DiscordCard, DriveCard, ProjectFolderCard, SerperCard } from "@/features/settings/connections";
import { FeaturedPacks } from "@/features/settings/featured";
import { Fact, Group, onOff, Toggle } from "@/features/settings/parts";
import type { SettingsResponse } from "@/features/types";
import { api } from "@/lib/api";
import { formatBytes } from "@/lib/format";
import { can } from "@/lib/perms";
import { keys } from "@/lib/realtime/handlers";
import { cn } from "@/lib/utils";
import { useMe } from "@/providers/app-providers";

const GiB = 1024 ** 3;

type SectionId = "general" | "ai" | "connections" | "notifications" | "catalog" | "app" | "server";

const SECTIONS: { id: SectionId; label: string; hint: string; icon: LucideIcon }[] = [
  { id: "general", label: "ทั่วไปและแบรนด์", hint: "ชื่อ สี และการติดต่อ", icon: Palette },
  { id: "ai", label: "AI", hint: "9router และงานที่ให้ AI ทำ", icon: Sparkles },
  { id: "connections", label: "การเชื่อมต่อ", hint: "Google Drive, Serper, Discord", icon: Blocks },
  { id: "notifications", label: "การแจ้งเตือน", hint: "กฎและช่องทางแจ้งเตือน", icon: Bell },
  { id: "catalog", label: "คลังและพื้นที่", hint: "แพ็กแนะนำและโควตา", icon: HardDrive },
  { id: "app", label: "แอปและอัปเดต", hint: "ปิดปรับปรุง ช่องทางอัปเดต โมดูล", icon: Rocket },
  { id: "server", label: "เซิร์ฟเวอร์", hint: "ค่าจาก env อ่านอย่างเดียว", icon: Server },
];

function Nav({ active, status }: { active: SectionId; status: Partial<Record<SectionId, "ok" | "warn">> }) {
  const url = useUrlState();
  return (
    <nav aria-label="หมวดการตั้งค่า" className="lg:sticky lg:top-6 lg:self-start">
      <ul className="flex gap-1 overflow-x-auto pb-1 lg:grid lg:overflow-visible lg:pb-0">
        {SECTIONS.map((s) => {
          const on = s.id === active;
          const Icon = s.icon;
          return (
            <li key={s.id} className="shrink-0">
              <button
                type="button"
                onClick={() => url.set({ section: s.id === "general" ? null : s.id })}
                aria-current={on ? "page" : undefined}
                className={cn(
                  "group flex w-full items-center gap-3 rounded-[var(--radius-control)] px-3 py-2 text-left transition-colors",
                  on ? "bg-primary-soft text-fg" : "text-muted hover:bg-surface-2 hover:text-fg",
                )}
              >
                <Icon className={cn("size-4 shrink-0", on ? "text-primary" : "text-subtle group-hover:text-muted")} aria-hidden />
                <span className="min-w-0 flex-1">
                  <span className="block truncate text-[13px] font-medium">{s.label}</span>
                  <span className="hidden truncate text-[12px] text-subtle lg:block">{s.hint}</span>
                </span>
                {status[s.id] ? <span className={cn("size-1.5 shrink-0 rounded-full", status[s.id] === "warn" ? "bg-warning" : "bg-success")} aria-label={status[s.id] === "warn" ? "ต้องตั้งค่า" : "พร้อม"} /> : null}
              </button>
            </li>
          );
        })}
      </ul>
    </nav>
  );
}

function SectionTitle({ id }: { id: SectionId }) {
  const s = SECTIONS.find((x) => x.id === id)!;
  return (
    <header className="grid gap-0.5">
      <h2 className="text-[18px] font-semibold tracking-[-0.01em]">{s.label}</h2>
      <p className="text-[13px] text-muted">{s.hint}</p>
    </header>
  );
}

function AccentPreview({ color }: { color: string }) {
  const valid = /^#[0-9a-f]{6}$/i.test(color);
  return (
    <div className="flex items-center gap-3 rounded-[var(--radius-control)] border border-border bg-surface-2 p-3" aria-hidden>
      <span className="inline-flex h-8 items-center rounded-[var(--radius-control)] px-3 text-[13px] font-medium text-white" style={{ background: valid ? color : "var(--primary)" }}>
        ปุ่มหลัก
      </span>
      <span className="inline-flex h-6 items-center rounded-[5px] px-2 text-[12px] font-medium" style={{ background: valid ? `color-mix(in srgb, ${color} 16%, transparent)` : "var(--primary-soft)", color: valid ? color : "var(--primary)" }}>
        ป้ายสถานะ
      </span>
      <span className="h-1.5 flex-1 overflow-hidden rounded-full bg-surface">
        <span className="block h-full w-2/3 rounded-full" style={{ background: valid ? color : "var(--primary)" }} />
      </span>
    </div>
  );
}

function SettingsContent() {
  const me = useMe();
  const url = useUrlState();
  const q = useQuery({ queryKey: keys.settings, queryFn: () => api<SettingsResponse>("v1/admin/settings") });
  const ai = useQuery({ queryKey: aiKeys.status, queryFn: () => api<AiStatus>("v1/admin/ai") });
  const editable = can(me, "settings.write");
  const requested = url.get("section") as SectionId;
  const active: SectionId = SECTIONS.some((s) => s.id === requested) ? requested : "general";

  if (q.error)
    return (
      <Panel>
        <QueryError error={q.error} retry={() => void q.refetch()} />
      </Panel>
    );
  if (!q.data) return <Skeleton className="h-96" />;
  const { settings: s, server } = q.data;
  // Remount groups when server values change, so drafts reset to the saved state.
  const v = (k: keyof typeof s) => JSON.stringify(s[k]);
  const status: Partial<Record<SectionId, "ok" | "warn">> = {
    ai: ai.data ? (ai.data.configured && ai.data.model ? "ok" : "warn") : undefined,
    app: s.maintenance.enabled ? "warn" : undefined,
  };

  return (
    <div className="grid gap-6 lg:grid-cols-[232px_minmax(0,1fr)] lg:gap-10">
      <Nav active={active} status={status} />
      <div className="grid max-w-[880px] content-start gap-6">
        <SectionTitle id={active} />

        {active === "general" ? (
          <>
            <Group key={v("branding")} name="branding" title="แบรนด์" description="ใช้ใน Admin Web และแอปเดสก์ท็อป" value={s.branding} editable={editable}>
              {(d, set) => (
                <>
                  <Field label="ชื่อผลิตภัณฑ์" htmlFor="b-name">
                    <Input id="b-name" maxLength={60} value={d.productName} onChange={(e) => set({ productName: e.target.value })} />
                  </Field>
                  <Field label="สีหลัก" htmlFor="b-accent" hint="รูปแบบ #RRGGBB">
                    <span className="flex items-center gap-2">
                      <input
                        id="b-accent-picker"
                        type="color"
                        aria-label="เลือกสี"
                        value={/^#[0-9a-f]{6}$/i.test(d.accent) ? d.accent : "#635bff"}
                        onChange={(e) => set({ accent: e.target.value.toUpperCase() })}
                        disabled={!editable}
                        className="h-9 w-12 cursor-pointer rounded-[var(--radius-control)] border border-border bg-surface"
                      />
                      <Input id="b-accent" maxLength={7} value={d.accent} onChange={(e) => set({ accent: e.target.value })} className="w-32 font-mono" />
                    </span>
                  </Field>
                  <AccentPreview color={d.accent} />
                </>
              )}
            </Group>
            <Group key={v("general")} name="general" title="ข้อมูลทั่วไป" description="ชื่อเว็บและช่องทางติดต่อที่แสดงในแอป" value={s.general} editable={editable}>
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
          </>
        ) : null}

        {active === "ai" ? <AiSection value={s.ai} editable={editable} canEditCatalog={can(me, "catalog.write")} /> : null}

        {active === "connections" ? (
          <>
            <DriveCard editable={editable} />
            <ProjectFolderCard editable={editable} />
            <SerperCard editable={editable} />
            <CloudflareCard editable={editable} />
            <DiscordCard configured={!!server.discord?.configured} source={server.discord?.source ?? null} editable={editable} />
          </>
        ) : null}

        {active === "notifications" ? (
          <>
            <Group key={v("notifications")} name="notifications" title="กฎการแจ้งเตือน" description="เงื่อนไขที่สร้างการแจ้งเตือนอัตโนมัติใน Admin" value={s.notifications} editable={editable}>
              {(d, set) => (
                <>
                  <Toggle id="n-jobs" label="งานล้มเหลว" checked={d.failedJobs} onChange={(failedJobs) => set({ failedJobs })} />
                  <Toggle id="n-svc" label="บริการออฟไลน์" description="ไม่มี heartbeat เกิน 2 นาที" checked={d.serviceDown} onChange={(serviceDown) => set({ serviceDown })} />
                  <Toggle id="n-bk" label="Backup ล้มเหลว" checked={d.backupFailures} onChange={(backupFailures) => set({ backupFailures })} />
                  <Toggle
                    id="n-discord"
                    label="ส่งไป Discord ด้วย"
                    description={server.discord?.configured ? "ทุกการแจ้งเตือนส่งเข้าช่อง Discord ที่เชื่อมไว้" : "เชื่อม Discord ในหมวดการเชื่อมต่อก่อน"}
                    checked={d.discord}
                    onChange={(discord) => set({ discord })}
                  />
                  <Field label="เตือนเมื่อพื้นที่ใช้ไปถึง (%)" htmlFor="n-storage" hint="50–99 เทียบกับโควตาในหมวดคลังและพื้นที่">
                    <Input id="n-storage" type="number" min={50} max={99} value={d.storageWarningPercent} onChange={(e) => set({ storageWarningPercent: Number(e.target.value) })} className="w-28" />
                  </Field>
                </>
              )}
            </Group>
          </>
        ) : null}

        {active === "catalog" ? (
          <>
            <FeaturedPacks ids={s["packs.featured"].ids} editable={can(me, "catalog.write")} />
            <Group key={v("storage")} name="storage" title="โควตาพื้นที่" description="Cloudflare R2 ไม่มี API บอกความจุ จึงใช้โควตาที่ตั้งเองนี้ในการเตือน" value={s.storage} editable={editable}>
              {(d, set) => (
                <Field label="โควตา (GiB)" htmlFor="quota" hint={d.quotaBytes ? `= ${formatBytes(d.quotaBytes)}` : "0 = ไม่ตั้งโควตา (ไม่เตือน)"}>
                  <Input id="quota" type="number" min={0} step={1} value={Math.round(d.quotaBytes / GiB)} onChange={(e) => set({ quotaBytes: Math.max(0, Math.round(Number(e.target.value))) * GiB })} className="w-40" />
                </Field>
              )}
            </Group>
          </>
        ) : null}

        {active === "app" ? (
          <>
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
            <Group key={v("updates")} name="updates" title="อัปเดตแอป" description="ช่องทางที่แอปใช้เมื่อผู้ใช้ไม่ได้เลือกเอง และเวอร์ชันต่ำสุดที่ยังใช้งานได้" value={s.updates} editable={editable}>
              {(d, set) => (
                <>
                  <Field label="ช่องทางเริ่มต้น" htmlFor="channel" hint="Beta ได้รับเวอร์ชัน prerelease (tag เช่น v0.3.0-beta.1) ด้วย">
                    <Select id="channel" value={d.defaultChannel} onChange={(e) => set({ defaultChannel: e.target.value as "stable" | "beta" })} className="w-40">
                      <option value="stable">Stable</option>
                      <option value="beta">Beta</option>
                    </Select>
                  </Field>
                  <Field label="เวอร์ชันขั้นต่ำ (บังคับอัปเดต)" htmlFor="min-version" hint="แอปที่ต่ำกว่านี้จะใช้งานไม่ได้จนกว่าจะอัปเดต เว้นว่างไว้ถ้าไม่บังคับ เช่น 0.2.0">
                    <Input id="min-version" className="w-40" inputMode="decimal" placeholder="0.2.0" value={d.minimumVersion ?? ""} onChange={(e) => set({ minimumVersion: e.target.value.trim() })} />
                  </Field>
                </>
              )}
            </Group>
            <Group key={v("flags")} name="flags" title="โมดูล" description="เปิดเฉพาะโมดูลที่มีระบบหลังบ้านรองรับจริง" value={s.flags} editable={editable}>
              {(d, set) => (
                <>
                  <Toggle id="f-plugins" label="Plugins catalog" description="แคตตาล็อก VST/AU/CLAP (ไม่มีระบบรัน plugin บนเซิร์ฟเวอร์)" checked={d.plugins} onChange={(plugins) => set({ plugins })} />
                  <Toggle id="f-analytics" label="Analytics" checked={d.analytics} onChange={(analytics) => set({ analytics })} />
                  <Toggle id="f-releases" label="Desktop releases" checked={d.releases} onChange={(releases) => set({ releases })} />
                  <Toggle id="f-backups" label="Backup & Recovery" checked={d.backups} onChange={(backups) => set({ backups })} />
                  <p className="text-[13px] text-muted">Billing เปิดปิดด้วย ENABLE_BILLING บนเซิร์ฟเวอร์เท่านั้น ตอนนี้{server.billing.enabled ? "เปิดอยู่" : "ปิดอยู่"}</p>
                </>
              )}
            </Group>
          </>
        ) : null}

        {active === "server" ? (
          <Panel>
            <PanelHeader title="ค่าจากเซิร์ฟเวอร์" description="เปลี่ยนได้จาก env บนเซิร์ฟเวอร์แล้ว deploy ใหม่ ความลับไม่แสดงที่นี่" />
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
        ) : null}
      </div>
    </div>
  );
}

export default function SettingsPage() {
  const me = useMe();
  const editable = can(me, "settings.write");
  return (
    <>
      <PageHeader title="Settings" description={editable ? "ทุกการตั้งค่าของระบบอยู่ที่นี่ ความลับเก็บเข้ารหัสบนเซิร์ฟเวอร์และไม่แสดงกลับมา" : "บทบาทของคุณดูได้อย่างเดียว"} />
      <Suspense>
        <SettingsContent />
      </Suspense>
    </>
  );
}
