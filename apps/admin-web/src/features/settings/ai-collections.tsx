"use client";

import { useQuery } from "@tanstack/react-query";
import { Archive, Check, Library, Pencil, Send, Sparkles, X } from "lucide-react";
import { useState } from "react";
import { StatusBadge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/field";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { api } from "@/lib/api";
import { formatRelative } from "@/lib/format";
import { useAction } from "@/lib/mutate";

interface Collection {
  id: string;
  title: string;
  description: string;
  status: "draft" | "published" | "archived";
  source: string;
  createdAt: number;
  publishedAt: number | null;
  samples: { id: string; name: string; pack: string }[];
}

const STATUS = {
  draft: { tone: "warning", label: "ร่าง รอตรวจ" },
  published: { tone: "success", label: "เผยแพร่แล้ว" },
  archived: { tone: "neutral", label: "เก็บแล้ว" },
} as const;

const collectionKeys = { list: ["ai", "collections"] as const };

function Row({ c, editable }: { c: Collection; editable: boolean }) {
  const [editing, setEditing] = useState(false);
  const [title, setTitle] = useState(c.title);
  const [description, setDescription] = useState(c.description);
  const act = useAction(
    ({ action, body }: { action: "publish" | "archive" | "update"; body?: object }) => api(`v1/admin/collections/${c.id}/${action}`, { method: "POST", body: body ?? {} }),
    { success: "บันทึกคอลเลกชันแล้ว", invalidate: [collectionKeys.list] },
  );
  const status = STATUS[c.status];
  return (
    <li className="px-4 py-3.5">
      <div className="flex flex-wrap items-start gap-3">
        <span className="mt-0.5 grid size-9 shrink-0 place-items-center rounded-[10px] bg-gradient-to-br from-primary/90 to-primary/50 text-white shadow-sm">
          <Library className="size-4" />
        </span>
        <div className="min-w-0 flex-1">
          {editing ? (
            <div className="grid gap-2">
              <Input aria-label="ชื่อคอลเลกชัน" value={title} maxLength={60} onChange={(e) => setTitle(e.target.value)} />
              <Input aria-label="คำอธิบาย" value={description} maxLength={240} onChange={(e) => setDescription(e.target.value)} />
            </div>
          ) : (
            <>
              <div className="flex flex-wrap items-center gap-2">
                <span className="text-[14px] font-semibold">{c.title}</span>
                <StatusBadge tone={status.tone} label={status.label} />
                {c.source === "ai" ? (
                  <span className="inline-flex items-center gap-1 text-[12px] text-primary">
                    <Sparkles className="size-3" />
                    AI ร่าง
                  </span>
                ) : null}
                <span className="text-[12px] tabular-nums text-muted">{formatRelative(c.publishedAt ?? c.createdAt)}</span>
              </div>
              {c.description ? <p className="mt-0.5 text-[13px] text-muted">{c.description}</p> : null}
            </>
          )}
          <details className="mt-1.5">
            <summary className="cursor-pointer text-[12px] text-muted hover:text-fg">{c.samples.length} เสียง</summary>
            <ul className="mt-1.5 grid gap-x-4 gap-y-0.5 text-[12px] sm:grid-cols-2">
              {c.samples.map((s) => (
                <li key={s.id} className="truncate">
                  {s.name} <span className="text-muted">· {s.pack}</span>
                </li>
              ))}
            </ul>
          </details>
        </div>
        {editable ? (
          <div className="flex shrink-0 flex-wrap gap-1">
            {editing ? (
              <>
                <Button size="sm" variant="primary" loading={act.isPending} onClick={() => act.mutate({ action: "update", body: { title, description } }, { onSuccess: () => setEditing(false) })}>
                  <Check className="size-3.5" />
                  บันทึก
                </Button>
                <Button size="sm" variant="ghost" onClick={() => setEditing(false)}>
                  <X className="size-3.5" />
                  ยกเลิก
                </Button>
              </>
            ) : (
              <>
                {c.status !== "published" ? (
                  <Button size="sm" variant="primary" loading={act.isPending && act.variables?.action === "publish"} onClick={() => act.mutate({ action: "publish" })}>
                    <Send className="size-3.5" />
                    เผยแพร่
                  </Button>
                ) : null}
                <Button size="sm" variant="ghost" onClick={() => setEditing(true)}>
                  <Pencil className="size-3.5" />
                  แก้ชื่อ
                </Button>
                {c.status !== "archived" ? (
                  <Button size="sm" variant="ghost" loading={act.isPending && act.variables?.action === "archive"} onClick={() => act.mutate({ action: "archive" })}>
                    <Archive className="size-3.5" />
                    เก็บ
                  </Button>
                ) : null}
              </>
            )}
          </div>
        ) : null}
      </div>
    </li>
  );
}

/** Weekly collections the AI drafts; the team publishes them to the app. */
export function AiCollections({ editable, canSendDigest }: { editable: boolean; canSendDigest: boolean }) {
  const list = useQuery({ queryKey: collectionKeys.list, queryFn: () => api<{ collections: Collection[] }>("v1/admin/collections") });
  const generate = useAction(() => api("v1/admin/collections/generate", { method: "POST" }), { success: "AI ร่างคอลเลกชันใหม่แล้ว", invalidate: [collectionKeys.list] });
  const digest = useAction(() => api("v1/admin/ai/digest", { method: "POST" }), { success: "ส่งสรุปวันนี้เข้า Discord แล้ว" });
  const items = list.data?.collections ?? [];
  return (
    <Panel>
      <PanelHeader
        title="คอลเลกชันประจำสัปดาห์"
        description="ทุกวันจันทร์ 9 โมง AI จัดชุดเสียงตามธีมจากเสียงที่คนฟังเยอะและเสียงใหม่ ทีมตรวจแล้วกดเผยแพร่ ผู้ใช้จะเห็นในหน้าแรกของแอป"
        actions={
          <div className="flex flex-wrap gap-2">
            {canSendDigest ? (
              <Button size="sm" variant="secondary" loading={digest.isPending} onClick={() => digest.mutate(undefined)} title="สรุปผู้ใช้ งาน AI และสิ่งที่ต้องดู ส่งทุกวัน 8 โมง">
                <Send className="size-3.5" />
                ส่งสรุปวันนี้เข้า Discord
              </Button>
            ) : null}
            {editable ? (
              <Button size="sm" variant="primary" loading={generate.isPending} onClick={() => generate.mutate(undefined)}>
                <Sparkles className="size-3.5" />
                ให้ AI ร่างตอนนี้
              </Button>
            ) : null}
          </div>
        }
      />
      {list.isPending ? (
        <p className="p-4 text-[13px] text-muted">กำลังโหลด</p>
      ) : items.length === 0 ? (
        <p className="p-6 text-center text-[13px] text-muted">ยังไม่มีคอลเลกชัน AI จะร่างชุดแรกในวันจันทร์ หรือกด &quot;ให้ AI ร่างตอนนี้&quot;</p>
      ) : (
        <ul className="divide-y divide-border">
          {items.map((c) => (
            <Row key={`${c.id}:${c.title}:${c.description}`} c={c} editable={editable} />
          ))}
        </ul>
      )}
    </Panel>
  );
}
