"use client";

import { useMutation, useQuery } from "@tanstack/react-query";
import { ImagePlus, Images, Link2, Search } from "lucide-react";
import { useRef, useState } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/field";
import { api, ApiError } from "@/lib/api";
import { errorMessage, useAction } from "@/lib/mutate";
import { keys } from "@/lib/realtime/handlers";
import { Dialog, DialogContent } from "@/components/ui/overlay";
import { CoverLibrary, uploadCover } from "./cover-library";

interface Candidate {
  url: string;
  title: string;
  source: string;
}

const COVERS = "v1/admin/cover-search/jobs";
function hostOf(url: string) {
  try {
    return new URL(url).hostname.replace(/^www\./, "");
  } catch {
    return url;
  }
}

/** A search result, shown as a server-side thumbnail: the CSP keeps third-party images out of the page. */
function CandidateTile({ packId, candidate, onPick, picking }: { packId: string; candidate: Candidate; onPick: () => void; picking: boolean }) {
  const preview = useQuery({
    queryKey: ["cover-preview", packId, candidate.url],
    queryFn: () => api<{ url: string }>(COVERS, { method: "POST", body: { action: "preview", packId, imageUrl: candidate.url } }),
    staleTime: Infinity,
    retry: false,
  });
  return (
    <li>
      <button type="button" onClick={onPick} disabled={picking || !preview.data} className="group grid w-full gap-1 text-left disabled:cursor-not-allowed" title={`${candidate.title}\n${candidate.source}`}>
        <span className="grid aspect-square place-items-center overflow-hidden rounded-[6px] border border-border bg-surface-2 group-enabled:group-hover:border-primary">
          {preview.data ? (
            // eslint-disable-next-line @next/next/no-img-element -- a data: URL made by the Core
            <img src={preview.data.url} alt="" className="size-full object-cover" />
          ) : preview.isError ? (
            <span className="p-2 text-center text-[12px] text-subtle">โหลดรูปนี้ไม่ได้</span>
          ) : (
            <span className="size-full animate-pulse bg-surface-2" />
          )}
        </span>
        <span className="truncate text-[12px] text-muted">{hostOf(candidate.source)}</span>
      </button>
    </li>
  );
}

/** Find a pack cover on the web, upload or paste one, or pull it from an image link. */
export function CoverEditor({ packId, title, currentCover }: { packId: string; title: string; currentCover?: string | null }) {
  const [query, setQuery] = useState(`"${title}" sample pack cover`);
  const [link, setLink] = useState("");
  const [candidates, setCandidates] = useState<Candidate[] | null>(null);
  const [notConfigured, setNotConfigured] = useState(false);
  const [libraryOpen, setLibraryOpen] = useState(false);
  const file = useRef<HTMLInputElement>(null);
  const done = { invalidate: [keys.packs, keys.library] };

  const find = useMutation({
    mutationFn: () => api<{ candidates: Candidate[] }>(COVERS, { method: "POST", body: { action: "find", packId, query } }),
    onSuccess: (r) => setCandidates(r.candidates),
    onError: (e) => {
      if (e instanceof ApiError && e.code === "CONFIG_REQUIRED") setNotConfigured(true);
      else toast.error(errorMessage(e));
    },
  });
  const pick = useAction((imageUrl: string) => api(COVERS, { method: "POST", body: { action: "select", packId, imageUrl } }), { success: "ตั้งปกแล้ว", ...done });
  const fromLink = useAction((imageUrl: string) => api(COVERS, { method: "POST", body: { action: "import", packId, imageUrl } }), { success: "ตั้งปกจากลิงก์แล้ว", ...done });
  const apply = useAction((coverAssetId: string) => api(`v1/admin/packs/${packId}/cover`, { method: "PUT", body: { coverAssetId } }), {
    success: "ตั้งปกจากคลังแล้ว",
    ...done,
  });
  const upload = useAction(
    async (image: Blob) => {
      const { coverAssetId } = await uploadCover(image);
      await api(`v1/admin/packs/${packId}/cover`, { method: "PUT", body: { coverAssetId } });
    },
    { success: "อัปโหลดปกแล้ว", ...done },
  );
  const busy = pick.isPending || fromLink.isPending || upload.isPending || apply.isPending;

  return (
    <div
      className="grid gap-4"
      onPaste={(e) => {
        const image = [...e.clipboardData.items].find((i) => i.type.startsWith("image/"))?.getAsFile();
        if (image) {
          e.preventDefault();
          upload.mutate(image);
        }
      }}
    >
      <div className="grid gap-2">
        <p className="text-[13px] font-medium">อัปโหลดเอง</p>
        <div className="flex flex-wrap items-center gap-2">
          <input
            ref={file}
            type="file"
            accept="image/png,image/jpeg,image/webp"
            className="hidden"
            onChange={(e) => {
              const chosen = e.target.files?.[0];
              if (chosen) upload.mutate(chosen);
              e.target.value = "";
            }}
          />
          <Button size="sm" onClick={() => file.current?.click()} loading={upload.isPending} disabled={busy}>
            <ImagePlus /> เลือกไฟล์รูป
          </Button>
          <Button size="sm" onClick={() => setLibraryOpen(true)} disabled={busy}>
            <Images /> เลือกจากคลัง
          </Button>
          <span className="text-[12px] text-muted">หรือคัดลอกรูปแล้วกด Ctrl+V / Cmd+V ในส่วนนี้</span>
        </div>
      </div>
      <Dialog open={libraryOpen} onOpenChange={setLibraryOpen}>
        <DialogContent title="เลือกปกจากคลัง" wide>
          <CoverLibrary selected={currentCover ?? undefined} busy={apply.isPending} onSelect={(cover) => apply.mutate(cover.id, { onSuccess: () => setLibraryOpen(false) })} />
        </DialogContent>
      </Dialog>

      <form
        className="grid gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          if (link.trim()) fromLink.mutate(link.trim(), { onSuccess: () => setLink("") });
        }}
      >
        <label htmlFor={`cover-link-${packId}`} className="text-[13px] font-medium">
          ใช้รูปจากลิงก์
        </label>
        <div className="flex gap-2">
          <Input id={`cover-link-${packId}`} type="url" inputMode="url" placeholder="https://… (ลิงก์ของรูปโดยตรง)" value={link} onChange={(e) => setLink(e.target.value)} />
          <Button type="submit" size="sm" disabled={!link.trim() || busy} loading={fromLink.isPending}>
            <Link2 /> ใช้รูปนี้
          </Button>
        </div>
      </form>

      <form
        className="grid gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          find.mutate();
        }}
      >
        <label htmlFor={`cover-query-${packId}`} className="text-[13px] font-medium">
          ค้นหาจากเว็บ
        </label>
        <div className="flex gap-2">
          <Input id={`cover-query-${packId}`} value={query} onChange={(e) => setQuery(e.target.value)} maxLength={200} />
          <Button type="submit" size="sm" disabled={!query.trim() || busy} loading={find.isPending}>
            <Search /> ค้นหา
          </Button>
        </div>
        {notConfigured ? (
          <p className="text-[12px] text-warning">การค้นหาจากเว็บยังไม่ได้ตั้งค่า Serper API key ตั้งได้ใน Settings → การเชื่อมต่อ ระหว่างนี้อัปโหลดหรือใช้ลิงก์ด้านบนได้</p>
        ) : null}
      </form>

      {candidates ? (
        candidates.length === 0 ? (
          <p className="text-[13px] text-muted">ไม่พบรูป ลองเปลี่ยนคำค้น เช่น ใส่ชื่อค่ายหรือตัดคำว่า sample pack ออก</p>
        ) : (
          <ul className="grid grid-cols-3 gap-2">
            {candidates.map((c) => (
              <CandidateTile key={c.url} packId={packId} candidate={c} picking={busy} onPick={() => pick.mutate(c.url)} />
            ))}
          </ul>
        )
      ) : null}
    </div>
  );
}
