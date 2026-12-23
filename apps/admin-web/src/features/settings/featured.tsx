"use client";

import { useQuery } from "@tanstack/react-query";
import { ArrowDown, ArrowUp, X } from "lucide-react";
import { useState } from "react";
import { Empty } from "@/components/page";
import { Button } from "@/components/ui/button";
import { Select } from "@/components/ui/field";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { api } from "@/lib/api";
import { useAction } from "@/lib/mutate";
import { keys } from "@/lib/realtime/handlers";

interface PackRow {
  id: string;
  title: string;
  state: string;
}

const MAX = 24;

/** Featured packs lead the app's pack list, in this order. */
export function FeaturedPacks({ ids, editable }: { ids: string[]; editable: boolean }) {
  const packs = useQuery({ queryKey: [...keys.packs, "management"], queryFn: () => api<{ packs: PackRow[] }>("v1/admin/pack-management") });
  const [adding, setAdding] = useState("");
  const save = useAction((next: string[]) => api("v1/admin/settings/packs.featured", { method: "PUT", body: { value: { ids: next }, reason: "Featured packs changed in Settings" } }), {
    success: "อัปเดตแพ็กแนะนำแล้ว",
    invalidate: [keys.settings, keys.packs],
  });
  const byId = new Map((packs.data?.packs ?? []).map((p) => [p.id, p]));
  const choices = (packs.data?.packs ?? []).filter((p) => p.state === "published" && !ids.includes(p.id)).sort((a, b) => a.title.localeCompare(b.title));
  const move = (i: number, by: number) => {
    const next = [...ids];
    const [item] = next.splice(i, 1);
    next.splice(i + by, 0, item!);
    save.mutate(next);
  };

  return (
    <Panel>
      <PanelHeader title="แพ็กแนะนำ" description={`ขึ้นก่อนในรายการแพ็กของแอปตามลำดับนี้ สูงสุด ${MAX} แพ็ก`} />
      {ids.length === 0 ? (
        <Empty title="ยังไม่มีแพ็กแนะนำ">เลือกแพ็กที่เผยแพร่แล้วด้านล่าง หรือจากเมนูของแพ็กในหน้า Sample Packs</Empty>
      ) : (
        <ol className="divide-y divide-border">
          {ids.map((id, i) => (
            <li key={id} className="flex items-center gap-3 px-4 py-2.5 text-[13px]">
              <span className="num w-6 text-right text-subtle">{i + 1}</span>
              <span className="min-w-0 flex-1 truncate">{byId.get(id)?.title ?? <span className="text-muted">แพ็กที่ไม่มีแล้ว</span>}</span>
              {editable ? (
                <span className="flex gap-1">
                  <Button size="icon" variant="ghost" aria-label="เลื่อนขึ้น" disabled={i === 0 || save.isPending} onClick={() => move(i, -1)}>
                    <ArrowUp />
                  </Button>
                  <Button size="icon" variant="ghost" aria-label="เลื่อนลง" disabled={i === ids.length - 1 || save.isPending} onClick={() => move(i, 1)}>
                    <ArrowDown />
                  </Button>
                  <Button size="icon" variant="ghost" aria-label="เอาออกจากแพ็กแนะนำ" disabled={save.isPending} onClick={() => save.mutate(ids.filter((x) => x !== id))}>
                    <X />
                  </Button>
                </span>
              ) : null}
            </li>
          ))}
        </ol>
      )}
      {editable ? (
        <div className="flex flex-wrap items-center gap-2 border-t border-border p-4">
          <Select aria-label="เลือกแพ็กที่จะแนะนำ" value={adding} onChange={(e) => setAdding(e.target.value)} className="min-w-64 flex-1" disabled={ids.length >= MAX}>
            <option value="">{ids.length >= MAX ? `แนะนำครบ ${MAX} แพ็กแล้ว` : "เลือกแพ็กที่เผยแพร่แล้ว"}</option>
            {choices.map((p) => (
              <option key={p.id} value={p.id}>
                {p.title}
              </option>
            ))}
          </Select>
          <Button variant="primary" disabled={!adding} loading={save.isPending} onClick={() => save.mutate([...ids, adding], { onSuccess: () => setAdding("") })}>
            เพิ่ม
          </Button>
        </div>
      ) : null}
    </Panel>
  );
}
