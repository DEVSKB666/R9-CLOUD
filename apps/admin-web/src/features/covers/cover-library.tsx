"use client";

import { useInfiniteQuery } from "@tanstack/react-query";
import { ImagePlus, Search } from "lucide-react";
import { useDeferredValue, useRef, useState } from "react";
import { Empty, QueryError } from "@/components/page";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/field";
import { Skeleton } from "@/components/ui/panel";
import { api } from "@/lib/api";
import { formatDateTime } from "@/lib/format";
import { useAction } from "@/lib/mutate";
import { keys } from "@/lib/realtime/handlers";

export type SavedCover = { id: string; createdAt: number; filename: string | null; packTitle: string | null; packCount: number };
type CoverPage = { covers: SavedCover[]; nextOffset: number | null };

export const coverLibraryKey = [...keys.packs, "cover-library"] as const;

export function coverThumbnail(id: string) {
  return `/api/core/v1/admin/covers/${id}/image`;
}

export async function uploadCover(image: Blob) {
  if (!["image/jpeg", "image/png", "image/webp"].includes(image.type)) {
    throw new Error("เลือกไฟล์ JPEG, PNG หรือ WebP");
  }
  if (image.size > 10 * 1024 * 1024) throw new Error("รูปใหญ่เกิน 10 MB");
  const data = await new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result).replace(/^data:[^,]*,/, ""));
    reader.onerror = () => reject(reader.error ?? new Error("อ่านไฟล์ไม่ได้"));
    reader.readAsDataURL(image);
  });
  const filename = image instanceof File ? image.name : undefined;
  return api<{ coverAssetId: string }>("v1/admin/covers", { method: "POST", body: { data, filename } });
}

export function CoverLibrary({ onSelect, canUpload = false, busy = false, selected }: {
  onSelect?: (cover: SavedCover) => void;
  canUpload?: boolean;
  busy?: boolean;
  selected?: string;
}) {
  const [search, setSearch] = useState("");
  const filter = useDeferredValue(search.trim());
  const file = useRef<HTMLInputElement>(null);
  const query = useInfiniteQuery({
    queryKey: [...coverLibraryKey, filter],
    initialPageParam: 0,
    queryFn: ({ pageParam }) => api<CoverPage>(`v1/admin/covers?${new URLSearchParams({ q: filter, offset: String(pageParam) })}`),
    getNextPageParam: (page) => page.nextOffset ?? undefined,
  });
  const upload = useAction(uploadCover, { success: "บันทึกรูปลงคลังแล้ว", invalidate: [coverLibraryKey] });
  const covers = query.data?.pages.flatMap((page) => page.covers) ?? [];

  return (
    <div className="grid gap-4">
      <div className="flex flex-wrap gap-2">
        <div className="relative min-w-44 flex-1">
          <Search className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-subtle" />
          <Input className="pl-9" value={search} maxLength={120} onChange={(e) => setSearch(e.target.value)} aria-label="ค้นหาปกในคลัง" placeholder="ชื่อไฟล์ ชื่อแพ็ก หรือรหัสปก" />
        </div>
        {canUpload && <div className="flex items-start">
          <input
            ref={file}
            type="file"
            accept="image/jpeg,image/png,image/webp"
            className="hidden"
            onChange={(e) => {
              const chosen = e.target.files?.[0];
              if (chosen) upload.mutate(chosen);
              e.target.value = "";
            }}
          />
          <Button variant="primary" onClick={() => file.current?.click()} loading={upload.isPending}><ImagePlus /> อัปโหลดปก</Button>
        </div>}
      </div>
      {query.isPending ? <Skeleton className="h-48" /> : query.error ? (
        <QueryError error={query.error} retry={() => void query.refetch()} />
      ) : !covers.length ? <Empty title={filter ? "ไม่พบปกที่ตรงกับคำค้น" : "ยังไม่มีปกในคลัง"} /> : (
        <ul className="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-4 xl:grid-cols-5">
          {covers.map((cover) => {
            const title = cover.filename ?? cover.packTitle ?? "ปกที่ยังไม่ได้ใช้";
            return (
              <li key={cover.id} className="min-w-0 overflow-hidden rounded-[var(--radius-panel)] border border-border bg-surface">
                <div className="aspect-square bg-surface-2">
                  {/* The thumbnail requires the current admin session. */}
                  {/* eslint-disable-next-line @next/next/no-img-element */}
                  <img src={coverThumbnail(cover.id)} alt="" width={256} height={256} loading="lazy" className="size-full object-cover" />
                </div>
                <div className="grid gap-2 p-2.5">
                  <div className="min-w-0">
                    <p className="truncate text-[13px] font-medium" title={title}>{title}</p>
                    <p className="mt-0.5 text-xs text-muted">{cover.packCount ? `ใช้กับ ${cover.packCount} แพ็ก` : formatDateTime(cover.createdAt)}</p>
                  </div>
                  {onSelect && <Button size="sm" onClick={() => onSelect(cover)} disabled={busy || selected === cover.id} aria-label={`ใช้ปก ${title} ${cover.id.slice(0, 8)}`}>
                    {selected === cover.id ? "กำลังใช้อยู่" : "ใช้ปกนี้"}
                  </Button>}
                </div>
              </li>
            );
          })}
        </ul>
      )}
      {query.hasNextPage && <div className="flex justify-center">
        <Button onClick={() => void query.fetchNextPage()} loading={query.isFetchingNextPage}>ดูปกเพิ่ม</Button>
      </div>}
    </div>
  );
}
