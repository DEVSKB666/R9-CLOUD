"use client";

import { useQuery } from "@tanstack/react-query";
import { Check, Eye, EyeOff, Music, Save, Trash2 } from "lucide-react";
import { useState } from "react";
import { PageHeader, QueryError } from "@/components/page";
import { StatusBadge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Field, Input } from "@/components/ui/field";
import { Panel, PanelHeader, Skeleton } from "@/components/ui/panel";
import { api } from "@/lib/api";
import { useAction } from "@/lib/mutate";
import { can } from "@/lib/perms";
import { useMe } from "@/providers/app-providers";

interface CredItem {
  key: string;
  configured: boolean;
  preview: string;
}

interface CredsResponse {
  credentials: CredItem[];
}

const LABELS: Record<string, { label: string; group: string; hint: string }> = {
  deezer_arl: { label: "ARL Token", group: "Deezer", hint: "คุกกี้ ARL จากบัญชี Deezer Premium" },
  tidal_access_token: { label: "Access Token", group: "Tidal", hint: "OAuth2 access token" },
  tidal_refresh_token: { label: "Refresh Token", group: "Tidal", hint: "OAuth2 refresh token" },
  tidal_user_id: { label: "User ID", group: "Tidal", hint: "รหัสผู้ใช้ Tidal" },
  tidal_country_code: { label: "Country Code", group: "Tidal", hint: "เช่น US, TH" },
  tidal_token_expiry: { label: "Token Expiry", group: "Tidal", hint: "Unix timestamp ที่ token หมดอายุ" },
  qobuz_token: { label: "User Token", group: "Qobuz", hint: "Auth token จากบัญชี Qobuz" },
  qobuz_app_id: { label: "App ID", group: "Qobuz", hint: "Application ID สำหรับ Qobuz API" },
  qobuz_app_secret: { label: "App Secret", group: "Qobuz", hint: "Application secret สำหรับลงนามคำขอ" },
};

const GROUPS = ["Deezer", "Tidal", "Qobuz"] as const;

function CredField({
  item,
  draft,
  onChange,
  editable,
}: {
  item: CredItem;
  draft: string | undefined;
  onChange: (value: string) => void;
  editable: boolean;
}) {
  const [visible, setVisible] = useState(false);
  const meta = LABELS[item.key];
  if (!meta) return null;

  const hasNewValue = draft !== undefined && draft !== "";
  const isClearing = draft === "";

  return (
    <Field label={meta.label} hint={meta.hint} htmlFor={`cred-${item.key}`}>
      <div className="flex items-center gap-2">
        <div className="relative flex-1">
          <Input
            id={`cred-${item.key}`}
            type={visible ? "text" : "password"}
            placeholder={item.configured ? item.preview : "ยังไม่ได้ตั้งค่า"}
            value={draft ?? ""}
            onChange={(e) => onChange(e.target.value)}
            disabled={!editable}
            className="pr-10 font-mono text-[13px]"
          />
          <button
            type="button"
            onClick={() => setVisible(!visible)}
            className="absolute right-2 top-1/2 -translate-y-1/2 text-subtle hover:text-fg"
            aria-label={visible ? "ซ่อน" : "แสดง"}
          >
            {visible ? <EyeOff className="size-4" /> : <Eye className="size-4" />}
          </button>
        </div>
        {item.configured && editable ? (
          <button
            type="button"
            onClick={() => onChange("")}
            className="text-subtle hover:text-danger"
            title="ลบ credential นี้"
          >
            <Trash2 className="size-4" />
          </button>
        ) : null}
        {item.configured && !hasNewValue && !isClearing ? (
          <StatusBadge tone="success" label="ตั้งค่าแล้ว" />
        ) : hasNewValue ? (
          <StatusBadge tone="warning" label="มีการแก้ไข" />
        ) : isClearing ? (
          <StatusBadge tone="destructive" label="จะลบ" />
        ) : null}
      </div>
    </Field>
  );
}

function DownloadsContent() {
  const me = useMe();
  const editable = can(me, "settings.write");
  const q = useQuery({
    queryKey: ["download-creds"],
    queryFn: () => api<CredsResponse>("v1/admin/download-creds"),
  });

  const [drafts, setDrafts] = useState<Record<string, string>>({});

  const save = useAction(
    () => {
      const entries = Object.entries(drafts)
        .filter(([, v]) => v !== undefined)
        .map(([key, value]) => ({ key, value }));
      return api("v1/admin/download-creds", {
        method: "PUT",
        body: { credentials: entries },
      });
    },
    {
      success: "บันทึก credentials แล้ว",
      invalidate: [["download-creds"]],
    },
  );

  const dirty = Object.keys(drafts).length > 0;

  if (q.error)
    return (
      <Panel>
        <QueryError error={q.error} retry={() => void q.refetch()} />
      </Panel>
    );
  if (!q.data) return <Skeleton className="h-96" />;

  const items = q.data.credentials;
  const configuredCount = items.filter((i: CredItem) => i.configured).length;

  return (
    <div className="grid max-w-[720px] gap-6">
      <Panel>
        <PanelHeader
          title="สถานะ"
          description={`ตั้งค่าแล้ว ${configuredCount} จาก ${items.length} รายการ — แอปเดสก์ท็อปจะดึง credentials เหล่านี้อัตโนมัติตอนเปิดแอป`}
        />
        <div className="flex gap-3 px-4 pb-4">
          {GROUPS.map((group) => {
            const groupItems = items.filter((i: CredItem) => LABELS[i.key]?.group === group);
            const allSet = groupItems.length > 0 && groupItems.every((i: CredItem) => i.configured);
            const someSet = groupItems.some((i: CredItem) => i.configured);
            return (
              <div
                key={group}
                className="flex items-center gap-2 rounded-[var(--radius-control)] border border-border bg-surface-2 px-3 py-2"
              >
                {allSet ? (
                  <Check className="size-4 text-success" />
                ) : (
                  <Music className="size-4 text-subtle" />
                )}
                <span className="text-[13px] font-medium">{group}</span>
                <StatusBadge
                  tone={allSet ? "success" : someSet ? "warning" : "neutral"}
                  label={allSet ? "พร้อม" : someSet ? "บางส่วน" : "ยังไม่ตั้ง"}
                />
              </div>
            );
          })}
        </div>
      </Panel>

      {GROUPS.map((group) => {
        const groupItems = items.filter((i: CredItem) => LABELS[i.key]?.group === group);
        if (groupItems.length === 0) return null;
        return (
          <Panel key={group}>
            <PanelHeader title={group} description={`Credentials สำหรับดาวน์โหลดเพลงจาก ${group}`} />
            <fieldset disabled={!editable} className="grid gap-4 p-4">
              {groupItems.map((item: CredItem) => (
                <CredField
                  key={item.key}
                  item={item}
                  draft={drafts[item.key]}
                  onChange={(v) =>
                    setDrafts((d) => {
                      const next = { ...d };
                      if (v === "" && !item.configured) {
                        delete next[item.key];
                      } else {
                        next[item.key] = v;
                      }
                      return next;
                    })
                  }
                  editable={editable}
                />
              ))}
            </fieldset>
          </Panel>
        );
      })}

      {editable ? (
        <div className="flex justify-end gap-2">
          {dirty ? (
            <Button size="sm" variant="ghost" onClick={() => setDrafts({})}>
              ยกเลิก
            </Button>
          ) : null}
          <Button
            size="sm"
            variant="primary"
            disabled={!dirty || save.isPending}
            onClick={() => save.mutateAsync(undefined).then(() => setDrafts({}))}
          >
            <Save className="mr-1.5 size-4" />
            บันทึก
          </Button>
        </div>
      ) : null}
    </div>
  );
}

export default function DownloadsPage() {
  const me = useMe();
  const editable = can(me, "settings.write");
  return (
    <>
      <PageHeader
        title="ดาวน์โหลดเพลง"
        description={
          editable
            ? "ตั้งค่า credentials สำหรับดาวน์โหลดเพลงจาก Deezer, Tidal และ Qobuz — แอปเดสก์ท็อปจะดึง credentials จากที่นี่อัตโนมัติ ผู้ใช้ไม่ต้องตั้งค่าเอง"
            : "ดูสถานะ credentials ดาวน์โหลดเพลง"
        }
      />
      <DownloadsContent />
    </>
  );
}
