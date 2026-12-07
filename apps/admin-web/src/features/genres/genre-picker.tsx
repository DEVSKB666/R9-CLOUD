"use client";

import { useQuery } from "@tanstack/react-query";
import { Check, Sparkles } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { QueryError } from "@/components/page";
import { api } from "@/lib/api";
import { useAction } from "@/lib/mutate";
import { keys } from "@/lib/realtime/handlers";
import { cn } from "@/lib/utils";

const MAX = 3;
export const genreKeys = { options: ["genres", "options"] as const, packs: ["genres", "packs"] as const };

export const GENRE_SOURCE: Record<string, string> = { admin: "ตั้งเอง", title: "จากชื่อแพ็ก", web: "จากเว็บ", ai: "จาก AI", "": "ยังไม่มีแนว" };

export function useGenreOptions(enabled = true) {
  return useQuery({
    queryKey: genreKeys.options,
    queryFn: () => api<{ genres: string[] }>("v1/admin/genres"),
    staleTime: Infinity,
    enabled,
  });
}

/** Choose a pack's genres from the system's list. Every sound in the pack follows. */
export function GenrePicker({ packId, current, onSaved }: { packId: string; current: string[]; onSaved?: () => void }) {
  const options = useGenreOptions();
  const [draft, setDraft] = useState<string[] | null>(null);
  const chosen = draft ?? current;
  const save = useAction((genres: string[]) => api(`v1/admin/packs/${packId}/genre`, { method: "PUT", body: { genres } }), {
    success: (r) => ((r as { genres: string[] }).genres.length ? "บันทึกแนวแล้ว เสียงทั้งแพ็กจะอัปเดตภายในไม่กี่นาที" : "ล้างแนวแล้ว ระบบจะหาให้อัตโนมัติ"),
    invalidate: [genreKeys.packs, keys.packs, keys.library],
  });
  const lookup = useAction((id: string) => api<{ state: string; genres?: string[]; reason?: string }>("v1/admin/pack-genres/lookup", { method: "POST", body: { packId: id } }), {
    success: (r) => (r.state === "found" ? `พบแนว: ${(r.genres ?? []).join(", ")}${r.reason ? ` (${r.reason})` : ""}` : r.state === "admin" ? "แพ็กนี้ตั้งแนวเองไว้แล้ว" : "หาไม่เจอ เลือกแนวเองได้เลย"),
    invalidate: [genreKeys.packs, keys.packs, keys.library],
  });
  const changed = chosen.join("|") !== current.join("|");
  const toggle = (g: string) => setDraft((draft) => {
    const list = draft ?? current;
    return list.includes(g) ? list.filter((x) => x !== g) : list.length < MAX ? [...list, g] : list;
  });
  const saved = () => {
    setDraft(null);
    onSaved?.();
  };

  return (
    <div className="grid gap-3">
      <p className="text-[12px] text-muted">เลือกได้สูงสุด {MAX} แนว เสียงทุกไฟล์ในแพ็กจะใช้แนวนี้ ยกเว้นเสียงที่ตั้งแนวแยกไว้เอง</p>
      {options.data ? (
        <ul className="flex flex-wrap gap-1.5" aria-label="แนวเพลง">
          {options.data.genres.map((g) => {
            const on = chosen.includes(g);
            return (
              <li key={g}>
                <button
                  type="button"
                  aria-pressed={on}
                  onClick={() => toggle(g)}
                  disabled={!on && chosen.length >= MAX}
                  className={cn(
                    "inline-flex items-center gap-1 rounded-full border px-2.5 py-1 text-[12px] transition-colors disabled:opacity-40",
                    on ? "border-primary bg-primary/15 text-fg" : "border-border text-muted hover:border-fg/40 hover:text-fg",
                  )}
                >
                  {on ? <Check className="size-3" aria-hidden /> : null}
                  {g}
                </button>
              </li>
            );
          })}
        </ul>
      ) : options.error ? (
        <QueryError error={options.error} retry={() => void options.refetch()} />
      ) : (
        <div className="h-16 animate-pulse rounded-[6px] bg-surface-2" />
      )}
      <div className="flex flex-wrap justify-between gap-2">
        <Button size="sm" variant="ghost" onClick={() => lookup.mutate(packId, { onSuccess: saved })} loading={lookup.isPending}>
          <Sparkles /> ให้ระบบหาแนวให้
        </Button>
        <Button size="sm" variant="primary" disabled={!changed} loading={save.isPending} onClick={() => save.mutate(chosen, { onSuccess: saved })}>
          บันทึกแนว
        </Button>
      </div>
    </div>
  );
}
