"use client";

import Link from "next/link";
import { useState } from "react";
import { ConfirmDialog } from "@/components/confirm";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/overlay";
import { Panel, PanelHeader } from "@/components/ui/panel";
import type { SettingsResponse } from "@/features/types";
import { api } from "@/lib/api";
import { useAction } from "@/lib/mutate";
import { keys } from "@/lib/realtime/handlers";

export type Groups = SettingsResponse["settings"];
export type GroupKey = keyof Groups;

/** One settings group: edit locally, save with a reason (audited, before/after recorded). */
export function Group<K extends GroupKey>({
  name,
  title,
  description,
  value,
  editable,
  children,
}: {
  name: K;
  title: React.ReactNode;
  description?: React.ReactNode;
  value: Groups[K];
  editable: boolean;
  children: (draft: Groups[K], set: (patch: Partial<Groups[K]>) => void) => React.ReactNode;
}) {
  const [draft, setDraft] = useState<Groups[K]>(value);
  const [confirm, setConfirm] = useState(false);
  const dirty = JSON.stringify(draft) !== JSON.stringify(value);
  const label = typeof title === "string" ? title : "การตั้งค่า";
  // The AI model is chosen from the router's live list in its own endpoint, never here.
  const body = name === "ai" ? Object.fromEntries(Object.entries(draft as object).filter(([k]) => k !== "model")) : draft;
  const save = useAction((reason: string) => api(`v1/admin/settings/${name}`, { method: "PUT", body: { value: body, reason } }), {
    success: `บันทึก ${label} แล้ว`,
    invalidate: [keys.settings, keys.system, keys.me, keys.releases, ["ai"]],
  });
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
      <ConfirmDialog
        open={confirm}
        onOpenChange={setConfirm}
        options={{ title: `บันทึก ${label}`, description: "ค่าก่อนและหลังแก้ไขจะถูกบันทึกใน Audit log", confirmLabel: "บันทึก", reason: true }}
        onConfirm={(reason) => save.mutateAsync(reason).then(() => undefined)}
      />
    </Panel>
  );
}

export function Toggle({ id, label, description, checked, onChange }: { id: string; label: string; description?: React.ReactNode; checked: boolean; onChange: (v: boolean) => void }) {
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

export function Fact({ label, value }: { label: string; value: React.ReactNode }) {
  return (
    <div className="flex items-center justify-between gap-4 border-t border-border py-2.5 text-[13px] first:border-t-0">
      <dt className="text-muted">{label}</dt>
      <dd className="text-right">{value}</dd>
    </div>
  );
}

export const onOff = (v: boolean) => (v ? <Badge tone="success">เปิด</Badge> : <Badge>ปิด</Badge>);

/** Where a moved setting now lives: shown on the page it came from. */
export function SettingsLink({ section, children }: { section: string; children: React.ReactNode }) {
  return (
    <Link href={`/settings?section=${section}`} className="text-[13px] font-medium text-primary hover:underline">
      {children}
    </Link>
  );
}
