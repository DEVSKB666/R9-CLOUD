"use client";

import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import Link from "next/link";
import { useState } from "react";
import { Empty, PageHeader, QueryError } from "@/components/page";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Field, Select } from "@/components/ui/field";
import { Dialog, DialogContent, Tabs, TabsList } from "@/components/ui/overlay";
import { Panel, Skeleton } from "@/components/ui/panel";
import { CoverLibrary, coverThumbnail, type SavedCover } from "@/features/covers/cover-library";
import { api } from "@/lib/api";
import { formatBytes, formatDateTime } from "@/lib/format";
import { useAction } from "@/lib/mutate";
import { can } from "@/lib/perms";
import { keys } from "@/lib/realtime/handlers";
import { useMe } from "@/providers/app-providers";

function ApplyCover({ cover, close }: { cover: SavedCover; close: () => void }) {
  const [packId, setPackId] = useState("");
  const packs = useQuery({
    queryKey: [...keys.packs, "management"],
    queryFn: () => api<{ packs: { id: string; title: string; state: string }[] }>("v1/admin/pack-management"),
  });
  const assign = useAction(() => api(`v1/admin/packs/${packId}/cover`, {
    method: "PUT",
    body: { coverAssetId: cover.id },
  }), { success: "ตั้งปกแพ็กแล้ว", invalidate: [keys.packs, keys.library] });
  return (
    <Dialog open onOpenChange={(open) => { if (!open) close(); }}>
      <DialogContent title="ใช้ปกกับแพ็ก">
        <form className="grid gap-4" onSubmit={(e) => {
          e.preventDefault();
          if (packId) assign.mutate(undefined, { onSuccess: close });
        }}>
          {/* eslint-disable-next-line @next/next/no-img-element -- session-scoped thumbnail */}
          <img src={coverThumbnail(cover.id)} alt="" width={96} height={96} className="rounded-lg border border-border object-cover" />
          {packs.error ? <QueryError error={packs.error} retry={() => void packs.refetch()} /> : (
            <Field label="Sample Pack" htmlFor="apply-cover-pack">
              <Select id="apply-cover-pack" value={packId} onChange={(e) => setPackId(e.target.value)} disabled={packs.isPending || assign.isPending}>
                <option value="">{packs.isPending ? "กำลังโหลดแพ็ก" : "เลือกแพ็ก"}</option>
                {packs.data?.packs.filter((p) => p.state !== "deleted").map((p) => <option key={p.id} value={p.id}>{p.title}{p.state === "draft" ? " (ฉบับร่าง)" : ""}</option>)}
              </Select>
            </Field>
          )}
          <div className="flex justify-end gap-2">
            <Button onClick={close}>ยกเลิก</Button>
            <Button type="submit" variant="primary" disabled={!packId} loading={assign.isPending}>ตั้งปก</Button>
          </div>
        </form>
      </DialogContent>
    </Dialog>
  );
}

type AudioUpload = {
  id: string; filename: string; kind: string; status: string;
  packTitle: string | null; bytes: number; createdAt: number;
};

function AudioUploads() {
  const query = useInfiniteQuery({
    queryKey: [...keys.library, "uploads"],
    initialPageParam: 0,
    queryFn: ({ pageParam }) => api<{ uploads: AudioUpload[]; nextOffset: number | null }>(`v1/admin/uploads?offset=${pageParam}`),
    getNextPageParam: (page) => page.nextOffset ?? undefined,
  });
  const uploads = query.data?.pages.flatMap((page) => page.uploads) ?? [];
  if (query.isPending) return <Skeleton className="h-48" />;
  if (query.error) return <QueryError error={query.error} retry={() => void query.refetch()} />;
  if (!uploads.length) return <Panel><Empty title="ยังไม่มีไฟล์เสียงที่อัปโหลดโดยตรง"><Link className="text-primary underline" href="/sources">ดูรายการนำเข้าจาก Drive</Link></Empty></Panel>;
  return <Panel>
    <ul className="divide-y divide-border">
      {uploads.map((file) => <li key={file.id} className="flex flex-wrap items-center gap-3 p-4">
        <div className="min-w-0 flex-1">
          <p className="truncate text-sm font-medium">{file.filename}</p>
          <p className="text-xs text-muted">{[file.packTitle, formatBytes(file.bytes), formatDateTime(file.createdAt)].filter(Boolean).join(" · ")}</p>
        </div>
        <Badge>{file.kind === "preview" ? "Preview" : "ต้นฉบับ"}</Badge>
        <Badge tone={file.status === "complete" ? "success" : "neutral"}>{file.status === "complete" ? "ตรวจสอบแล้ว" : "รอตรวจสอบ"}</Badge>
        <Link className="text-sm text-primary underline" href={`/library?text=${encodeURIComponent(file.filename)}`}>ดูในคลังเสียง</Link>
      </li>)}
    </ul>
    {query.hasNextPage && <div className="flex justify-center border-t border-border p-3">
      <Button onClick={() => void query.fetchNextPage()} loading={query.isFetchingNextPage}>โหลดเพิ่ม</Button>
    </div>}
  </Panel>;
}

export default function FilesPage() {
  const writable = can(useMe(), "catalog.write");
  const [tab, setTab] = useState("covers");
  const [chosen, setChosen] = useState<SavedCover | null>(null);
  return (
    <>
      <PageHeader title="คลังไฟล์" description="นำรูปปกกลับมาใช้กับ Sample Pack และตรวจรายการเสียงที่อัปโหลด" />
      <Tabs value={tab} onValueChange={setTab}>
        <TabsList items={[{ value: "covers", label: "รูปปก" }, { value: "audio", label: "เสียงที่อัปโหลด" }]} />
      </Tabs>
      <div className="mt-4">
        {tab === "covers" ? <CoverLibrary canUpload={writable} onSelect={writable ? setChosen : undefined} /> : <AudioUploads />}
      </div>
      {chosen && <ApplyCover cover={chosen} close={() => setChosen(null)} />}
    </>
  );
}
