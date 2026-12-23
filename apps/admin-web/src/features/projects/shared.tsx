"use client";

import { Loader2, Music2, UploadCloud, X } from "lucide-react";
import { useCallback, useMemo, useRef, useState } from "react";
import { toast } from "sonner";
import { StatusBadge, type Tone } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Field, Input } from "@/components/ui/field";
import { Dialog, DialogContent } from "@/components/ui/overlay";
import type { ProjectStatus } from "@/features/types";
import { api, ApiError } from "@/lib/api";
import { formatBytes } from "@/lib/format";
import { errorMessage } from "@/lib/mutate";
import { cn } from "@/lib/utils";

/* ---------------------------------------------------------------- status */

const STATUS: Record<ProjectStatus, { tone: Tone; label: string }> = {
  uploading: { tone: "primary", label: "กำลังอัปโหลด" },
  processing: { tone: "warning", label: "กำลังประมวลผล" },
  ready: { tone: "success", label: "พร้อมใช้งาน" },
  failed: { tone: "destructive", label: "ประมวลผลไม่สำเร็จ" },
};

export function ProjectStatusBadge({ status }: { status: ProjectStatus }) {
  const s = STATUS[status] ?? STATUS.processing;
  return <StatusBadge tone={s.tone} label={s.label} />;
}

/* ---------------------------------------------------------------- cover + plugin art */

/** A deterministic duotone from any string, so a project without a cover still
 *  reads as its own thing rather than a blank tile. */
function hueOf(seed: string): number {
  let hash = 0;
  for (let i = 0; i < seed.length; i++) hash = (hash * 31 + seed.charCodeAt(i)) | 0;
  return Math.abs(hash) % 360;
}

function initials(name: string): string {
  const words = name.trim().split(/[\s_\-]+/).filter(Boolean);
  if (words.length === 0) return "?";
  if (words.length === 1) return words[0]!.slice(0, 2).toUpperCase();
  return (words[0]![0]! + words[1]![0]!).toUpperCase();
}

export function CoverArt({ title, url, className }: { title: string; url?: string | null; className?: string }) {
  const hue = hueOf(title);
  if (url) {
    // eslint-disable-next-line @next/next/no-img-element
    return <img src={url} alt="" className={cn("size-full object-cover", className)} loading="lazy" />;
  }
  return (
    <div
      className={cn("grid size-full place-items-center", className)}
      style={{ background: `linear-gradient(135deg, hsl(${hue} 62% 46%), hsl(${(hue + 48) % 360} 68% 32%))` }}
      aria-hidden
    >
      <Music2 className="size-1/4 max-h-10 max-w-10 text-white/85" strokeWidth={1.5} />
    </div>
  );
}

export function PluginIcon({ name, url, className }: { name: string; url?: string | null; className?: string }) {
  const hue = hueOf(name);
  if (url) {
    // eslint-disable-next-line @next/next/no-img-element
    return <img src={url} alt="" className={cn("rounded-[8px] object-cover", className)} loading="lazy" />;
  }
  return (
    <div
      className={cn("grid place-items-center rounded-[8px] text-[13px] font-semibold text-white", className)}
      style={{ background: `linear-gradient(135deg, hsl(${hue} 55% 42%), hsl(${(hue + 40) % 360} 60% 30%))` }}
      aria-hidden
    >
      {initials(name)}
    </div>
  );
}

function iconContentType(file: File): string {
  if (file.type) return file.type;
  if (/\.png$/i.test(file.name)) return "image/png";
  if (/\.jpe?g$/i.test(file.name)) return "image/jpeg";
  if (/\.webp$/i.test(file.name)) return "image/webp";
  if (/\.svg$/i.test(file.name)) return "image/svg+xml";
  return "";
}

const PLUGIN_KIND: Record<string, string> = { instrument: "เครื่องดนตรี", effect: "เอฟเฟกต์" };
const PLUGIN_SOURCE: Record<string, string> = { vst: "VST/AU", native: "มากับ FL Studio", preset: "จากไฟล์พรีเซ็ต" };

/** A plugin dependency with its picture: found automatically from the web, or
 *  uploaded by staff (which always wins). Without one, an initials badge. */
export function PluginCard({
  plugin,
  canUpload,
  onUploaded,
}: {
  plugin: { pluginKey: string; displayName: string; kind: string; source?: string; assetCount: number; iconUrl: string | null };
  canUpload: boolean;
  onUploaded: () => void;
}) {
  const inputRef = useRef<HTMLInputElement>(null);
  const [busy, setBusy] = useState(false);

  async function upload(file: File) {
    const contentType = iconContentType(file);
    if (!["image/png", "image/jpeg", "image/webp", "image/svg+xml"].includes(contentType)) {
      toast.error("รองรับไฟล์ PNG, JPEG, WebP หรือ SVG");
      return;
    }
    try {
      setBusy(true);
      const digest = await sha256(file);
      const created = await api<{ uploadUrl: string }>(`v1/admin/plugin-icons/${plugin.pluginKey}`, { method: "POST", body: { bytes: file.size, sha256: digest, contentType } });
      const put = await fetch(created.uploadUrl, { method: "PUT", headers: { "content-type": contentType }, body: file });
      if (!put.ok) throw new ApiError(put.status, "UPLOAD_FAILED", "อัปโหลดรูปไม่สำเร็จ");
      await api(`v1/admin/plugin-icons/${plugin.pluginKey}/complete`, { method: "POST" });
      toast.success("อัปเดตรูปปลั๊กอินแล้ว");
      onUploaded();
    } catch (error) {
      toast.error(error instanceof ApiError ? errorMessage(error) : error instanceof Error ? error.message : "อัปโหลดไม่สำเร็จ");
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="overflow-hidden rounded-[var(--radius-panel)] border border-border bg-surface">
      <div className="group relative aspect-[16/10] bg-bg">
        <PluginIcon name={plugin.displayName} url={plugin.iconUrl} className="size-full rounded-none text-[22px]" />
        {plugin.assetCount > 1 ? (
          <span className="num absolute right-2 top-2 rounded-full bg-black/60 px-2 py-0.5 text-[11px] font-semibold text-white">×{plugin.assetCount}</span>
        ) : null}
        {canUpload ? (
          <>
            <button
              type="button"
              onClick={() => inputRef.current?.click()}
              disabled={busy}
              className="absolute inset-0 grid place-items-center bg-bg/70 text-[12px] font-medium text-fg opacity-0 transition-opacity focus-visible:opacity-100 group-hover:opacity-100 disabled:opacity-100"
            >
              {busy ? <Loader2 className="size-4 animate-spin" /> : "เปลี่ยนรูป"}
            </button>
            <input ref={inputRef} type="file" accept="image/png,image/jpeg,image/webp,image/svg+xml" className="hidden" onChange={(e) => e.target.files?.[0] && upload(e.target.files[0])} />
          </>
        ) : null}
      </div>
      <div className="min-w-0 p-3">
        <p className="truncate text-sm font-semibold text-fg" title={plugin.displayName}>
          {plugin.displayName}
        </p>
        <p className="truncate text-[12px] text-muted">
          {[PLUGIN_KIND[plugin.kind] ?? "ปลั๊กอิน", plugin.source ? PLUGIN_SOURCE[plugin.source] : null].filter(Boolean).join(" · ")}
        </p>
        <p className="num text-[12px] text-subtle">
          {plugin.source === "preset" ? `${plugin.assetCount} ไฟล์พรีเซ็ต` : `ใช้ ${plugin.assetCount} ครั้งในโปรเจกต์`}
        </p>
      </div>
    </div>
  );
}

/* ---------------------------------------------------------------- waveform */

function decodePeaks(data: string | undefined, buckets: number): number[] {
  if (!data) return [];
  let binary: string;
  try {
    binary = atob(data);
  } catch {
    return [];
  }
  const pairs = Math.floor(binary.length / 2);
  if (pairs === 0) return [];
  const raw: number[] = [];
  for (let i = 0; i + 1 < binary.length; i += 2) {
    const low = (binary.charCodeAt(i) << 24) >> 24; // signed i8
    const high = (binary.charCodeAt(i + 1) << 24) >> 24;
    raw.push(Math.max(Math.abs(low), Math.abs(high)) / 127);
  }
  if (raw.length <= buckets) return raw;
  // Downsample to a fixed bar count by taking the peak of each window.
  const out: number[] = [];
  const step = raw.length / buckets;
  for (let b = 0; b < buckets; b++) {
    let peak = 0;
    for (let i = Math.floor(b * step); i < Math.floor((b + 1) * step); i++) peak = Math.max(peak, raw[i] ?? 0);
    out.push(peak);
  }
  return out;
}

export function Waveform({ data, bars = 64, className, active = false }: { data?: string; bars?: number; className?: string; active?: boolean }) {
  const peaks = useMemo(() => decodePeaks(data, bars), [data, bars]);
  if (peaks.length === 0) {
    return <div className={cn("flex items-center text-[12px] text-subtle", className)}>ไม่มีคลื่นเสียง</div>;
  }
  return (
    <div className={cn("flex h-full items-center gap-px", className)} aria-hidden>
      {peaks.map((p, i) => (
        <span
          key={i}
          className={cn("w-full flex-1 rounded-full", active ? "bg-primary" : "bg-border-strong")}
          style={{ height: `${Math.max(6, Math.round(p * 100))}%` }}
        />
      ))}
    </div>
  );
}

/* ---------------------------------------------------------------- upload */

/** SHA-256 of a (small) file — used only for plugin-icon uploads, which are
 *  capped at a couple of MB. Project ZIPs are never hashed in the browser. */
async function sha256(file: File): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", await file.arrayBuffer());
  return Array.from(new Uint8Array(digest), (b) => b.toString(16).padStart(2, "0")).join("");
}

// Google Drive resumable uploads accept chunks that are a multiple of 256 KiB.
// 32 MiB keeps round-trips low (fast) while allowing resume on a dropped chunk.
const CHUNK = 32 * 1024 * 1024;

type ChunkResult = { status: number; body: string };

/** PUT one chunk to the Drive resumable session URI. Uses XHR so a 308
 *  "resume incomplete" is read directly (fetch would try to follow it) and so
 *  upload progress and abort work. */
function putChunk(
  url: string,
  blob: Blob,
  start: number,
  total: number,
  onLoaded: (loaded: number) => void,
  signal: AbortSignal,
): Promise<ChunkResult> {
  return new Promise((resolve, reject) => {
    const xhr = new XMLHttpRequest();
    xhr.open("PUT", url);
    xhr.setRequestHeader("Content-Range", `bytes ${start}-${start + blob.size - 1}/${total}`);
    xhr.upload.onprogress = (e) => {
      if (e.lengthComputable) onLoaded(start + e.loaded);
    };
    xhr.onload = () => resolve({ status: xhr.status, body: xhr.responseText });
    xhr.onerror = () => reject(new Error("เครือข่ายขัดข้อง"));
    const onAbort = () => xhr.abort();
    xhr.onabort = () => reject(new DOMException("aborted", "AbortError"));
    signal.addEventListener("abort", onAbort, { once: true });
    xhr.send(blob);
  });
}

/** Stream a file to a Drive resumable session in chunks; returns the Drive file
 *  id. Retries a failed chunk a few times (resume) and honors cancellation.
 *  Never reads the whole file into memory — each chunk is a lazy Blob slice. */
async function uploadResumable(
  url: string,
  file: File,
  onProgress: (ratio: number) => void,
  signal: AbortSignal,
): Promise<string> {
  const total = file.size;
  let start = 0;
  while (start < total) {
    const slice = file.slice(start, Math.min(start + CHUNK, total));
    let attempt = 0;
    for (;;) {
      try {
        const { status, body } = await putChunk(url, slice, start, total, (loaded) => onProgress(loaded / total), signal);
        if (status === 200 || status === 201) {
          const id = (() => {
            try {
              return JSON.parse(body).id as string | undefined;
            } catch {
              return undefined;
            }
          })();
          if (id) return id;
          throw new Error("ไม่ได้รับรหัสไฟล์จาก Google Drive");
        }
        if (status === 308) {
          start += slice.size;
          break;
        }
        if (status === 404 || status === 410) throw new Error("เซสชันอัปโหลดหมดอายุ ลองอัปโหลดใหม่");
        throw new Error(`อัปโหลดไม่สำเร็จ (${status})`);
      } catch (e) {
        if (e instanceof DOMException && e.name === "AbortError") throw e;
        if (++attempt > 5) throw e instanceof Error ? e : new Error("อัปโหลดไม่สำเร็จ");
        await new Promise((r) => setTimeout(r, 800 * attempt));
      }
    }
  }
  throw new Error("อัปโหลดไม่สมบูรณ์");
}

type Phase = "idle" | "uploading" | "finishing";

export function ProjectUploadDialog({ open, onOpenChange, onDone }: { open: boolean; onOpenChange: (v: boolean) => void; onDone: () => void }) {
  const [file, setFile] = useState<File | null>(null);
  const [title, setTitle] = useState("");
  const [category, setCategory] = useState("");
  const [phase, setPhase] = useState<Phase>("idle");
  const [ratio, setRatio] = useState(0);
  const [dragging, setDragging] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);
  const abortRef = useRef<AbortController | null>(null);
  const busy = phase !== "idle";

  const pick = useCallback((f: File | null) => {
    if (!f) return;
    if (!/\.zip$/i.test(f.name)) {
      toast.error("รองรับเฉพาะไฟล์ .zip ของโปรเจกต์");
      return;
    }
    setFile(f);
    setTitle((t) => t || f.name.replace(/\.zip$/i, ""));
  }, []);

  function reset() {
    setFile(null);
    setTitle("");
    setCategory("");
    setPhase("idle");
    setRatio(0);
  }

  function cancel() {
    if (phase === "uploading") {
      abortRef.current?.abort();
      return;
    }
    onOpenChange(false);
    reset();
  }

  async function submit() {
    if (!file || !title.trim() || busy) return;
    let projectId: string | null = null;
    const controller = new AbortController();
    abortRef.current = controller;
    try {
      setPhase("uploading");
      setRatio(0);
      const created = await api<{ id: string; uploadUrl: string }>("v1/admin/projects", {
        method: "POST",
        // Send our origin so Google enables CORS on the resumable session URI
        // the browser uploads the chunks to directly.
        body: { title: title.trim(), category: category.trim(), bytes: file.size, origin: window.location.origin },
      });
      projectId = created.id;
      const fileId = await uploadResumable(created.uploadUrl, file, setRatio, controller.signal);
      setPhase("finishing");
      await api(`v1/admin/projects/${created.id}/complete`, { method: "POST", body: { fileId } });
      toast.success("อัปโหลดโปรเจกต์แล้ว กำลังประมวลผล…");
      onDone();
      onOpenChange(false);
      reset();
    } catch (error) {
      // Roll back the half-made project so nothing is left in "uploading".
      if (projectId) void api(`v1/admin/projects/${projectId}`, { method: "DELETE" }).catch(() => {});
      if (error instanceof DOMException && error.name === "AbortError") {
        toast.info("ยกเลิกการอัปโหลดแล้ว");
      } else {
        toast.error(error instanceof ApiError ? errorMessage(error) : error instanceof Error ? error.message : "อัปโหลดไม่สำเร็จ");
      }
      setPhase("idle");
      setRatio(0);
    } finally {
      abortRef.current = null;
    }
  }

  return (
    <Dialog
      open={open}
      onOpenChange={(v) => {
        if (v) {
          onOpenChange(true);
        } else if (phase === "uploading" || phase === "finishing") {
          // Don't let an outside click drop an in-flight upload silently.
        } else {
          onOpenChange(false);
          reset();
        }
      }}
    >
      <DialogContent title="อัปโหลดโปรเจกต์" description="ไฟล์ .zip ของโปรเจกต์ FL Studio — อัปโหลดตรงเข้า Google Drive ไม่ผ่านเซิร์ฟเวอร์ API" wide>
        <div className="grid gap-4">
          <button
            type="button"
            onClick={() => inputRef.current?.click()}
            onDragOver={(e) => {
              e.preventDefault();
              setDragging(true);
            }}
            onDragLeave={() => setDragging(false)}
            onDrop={(e) => {
              e.preventDefault();
              setDragging(false);
              pick(e.dataTransfer.files?.[0] ?? null);
            }}
            className={cn(
              "grid place-items-center gap-2 rounded-[var(--radius-panel)] border border-dashed px-6 py-10 text-center transition-colors",
              dragging ? "border-primary bg-primary-soft" : "border-border hover:border-border-strong",
            )}
          >
            <UploadCloud className={cn("size-7 shrink-0", dragging ? "text-primary" : "text-subtle")} />
            {file ? (
              <span className="flex min-w-0 max-w-full items-baseline justify-center gap-1 text-sm text-fg">
                <span className="min-w-0 truncate">{file.name}</span>
                <span className="num shrink-0 text-muted">· {formatBytes(file.size)}</span>
              </span>
            ) : (
              <>
                <span className="text-sm font-medium text-fg">ลากไฟล์ .zip มาวาง หรือคลิกเพื่อเลือก</span>
                <span className="text-[13px] text-muted">ไม่จำกัดขนาดไฟล์</span>
              </>
            )}
            <input ref={inputRef} type="file" accept=".zip,application/zip" className="hidden" onChange={(e) => pick(e.target.files?.[0] ?? null)} />
          </button>

          <div className="grid gap-4 sm:grid-cols-2">
            <Field label="ชื่อโปรเจกต์" htmlFor="pr-title">
              <Input id="pr-title" value={title} onChange={(e) => setTitle(e.target.value)} placeholder="เช่น Thai Remix 2027" disabled={busy} />
            </Field>
            <Field label="หมวดหมู่" htmlFor="pr-cat" hint="เว้นว่างได้">
              <Input id="pr-cat" value={category} onChange={(e) => setCategory(e.target.value)} placeholder="เช่น EDM, Hip-Hop" disabled={busy} />
            </Field>
          </div>

          {busy ? (
            <div className="grid gap-1.5">
              <div className="flex items-center justify-between text-[13px] text-muted">
                <span className="flex items-center gap-2">
                  <Loader2 className="size-3.5 animate-spin" />
                  {phase === "uploading" ? "กำลังอัปโหลดไป Google Drive…" : "กำลังเริ่มประมวลผล…"}
                </span>
                {phase === "uploading" ? <span className="num">{Math.round(ratio * 100)}%</span> : null}
              </div>
              <div className="h-1.5 overflow-hidden rounded-full bg-surface-2">
                <div
                  className={cn("h-full rounded-full bg-primary", phase === "finishing" && "animate-pulse")}
                  style={{ width: `${phase === "uploading" ? Math.max(2, Math.round(ratio * 100)) : 100}%`, transition: "width 150ms linear" }}
                />
              </div>
            </div>
          ) : null}

          <div className="flex justify-end gap-2">
            <Button onClick={cancel} disabled={phase === "finishing"}>
              <X /> ยกเลิก
            </Button>
            <Button variant="primary" onClick={submit} loading={busy} disabled={!file || !title.trim() || busy}>
              <UploadCloud /> อัปโหลด
            </Button>
          </div>
        </div>
      </DialogContent>
    </Dialog>
  );
}
