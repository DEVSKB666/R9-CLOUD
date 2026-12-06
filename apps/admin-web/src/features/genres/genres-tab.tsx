"use client";

import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { Empty, QueryError, Stat, StatRow } from "@/components/page";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent } from "@/components/ui/overlay";
import { Panel, PanelHeader, Skeleton } from "@/components/ui/panel";
import { api } from "@/lib/api";
import { formatNumber } from "@/lib/format";
import { can } from "@/lib/perms";
import { useMe } from "@/providers/app-providers";
import { GENRE_SOURCE, GenrePicker, genreKeys } from "./genre-picker";

interface PackGenre {
  id: string;
  title: string;
  sounds: number;
  genres: string[];
  source: "admin" | "title" | "web" | "";
  evidence: string | null;
  lookup: string | null;
}

const PLACEHOLDERS = ["", "electronic", "uncategorized", "unknown", "other"];

/** A pack's stored genre field as a list, without placeholders such as "Electronic". */
export function splitGenres(field: string): string[] {
  return field
    .split(",")
    .map((g) => g.trim())
    .filter((g) => !PLACEHOLDERS.includes(g.toLowerCase()));
}

function hostOf(url: string) {
  try {
    return new URL(url).hostname.replace(/^www\./, "");
  } catch {
    return "";
  }
}

/** Every pack's genre in one place: what still needs one first. */
export function GenresTab() {
  const me = useMe();
  const write = can(me, "catalog.write");
  const [editing, setEditing] = useState<PackGenre | null>(null);
  const q = useQuery({ queryKey: genreKeys.packs, queryFn: () => api<{ packs: PackGenre[]; webLookup: boolean }>("v1/admin/pack-genres"), refetchInterval: 30_000 });
  if (q.error) return <Panel><QueryError error={q.error} retry={() => void q.refetch()} /></Panel>;
  if (!q.data) return <Skeleton className="h-48" />;
  const packs = [...q.data.packs].sort((a, b) => Number(a.genres.length > 0) - Number(b.genres.length > 0) || a.title.localeCompare(b.title));
  const missing = packs.filter((p) => p.genres.length === 0);
  const count = (source: string) => packs.filter((p) => p.source === source).length;

  return (
    <div className="grid gap-6">
      <StatRow>
        <Stat label="ยังไม่มีแนว" value={formatNumber(missing.length)} />
        <Stat label="ตั้งเอง" value={formatNumber(count("admin"))} />
        <Stat label="จากชื่อแพ็ก" value={formatNumber(count("title"))} />
        <Stat label="จากเว็บ" value={formatNumber(count("web"))} />
      </StatRow>
      <Panel>
        <PanelHeader
          title="แนวเพลงของแต่ละแพ็ก"
          description={
            q.data.webLookup
              ? "ระบบหาแนวให้แพ็กใหม่อัตโนมัติ: ดูจากชื่อแพ็กก่อน แล้วค้นหน้า Splice และเว็บอื่น ถ้าไม่เจอจะรอให้เลือกเอง"
              : "ระบบหาแนวจากชื่อแพ็กให้อัตโนมัติ การค้นจาก Splice และเว็บอื่นต้องตั้ง Serper API key ในแท็บ \"ปก\" ก่อน"
          }
        />
        {packs.length === 0 ? (
          <Empty title="ยังไม่มีแพ็กที่เผยแพร่" />
        ) : (
          <ul className="divide-y divide-border">
            {packs.map((p) => (
              <li key={p.id} className="flex flex-wrap items-center gap-3 px-4 py-2.5 text-[13px]">
                <span className="min-w-0 flex-1">
                  <span className="block truncate">{p.title}</span>
                  <span className="block text-[12px] text-muted">
                    {formatNumber(p.sounds)} เสียง
                    {p.source ? ` · ${GENRE_SOURCE[p.source]}` : p.lookup === "none" ? " · ระบบหาไม่เจอ เลือกเอง" : ""}
                    {p.source === "web" && p.evidence ? ` (${hostOf(p.evidence)})` : ""}
                  </span>
                </span>
                <span className="flex flex-wrap gap-1">
                  {p.genres.length ? p.genres.map((g) => <Badge key={g}>{g}</Badge>) : <Badge tone="warning">ยังไม่มีแนว</Badge>}
                </span>
                {write ? (
                  <Button size="sm" variant={p.genres.length ? "ghost" : "primary"} onClick={() => setEditing(p)}>
                    {p.genres.length ? "แก้แนว" : "เลือกแนว"}
                  </Button>
                ) : null}
              </li>
            ))}
          </ul>
        )}
      </Panel>
      <Dialog open={!!editing} onOpenChange={(open) => !open && setEditing(null)}>
        {editing ? (
          <DialogContent title={`แนวเพลงของ ${editing.title}`} wide>
            <GenrePicker key={editing.id} packId={editing.id} current={editing.genres} onSaved={() => setEditing(null)} />
          </DialogContent>
        ) : null}
      </Dialog>
    </div>
  );
}
