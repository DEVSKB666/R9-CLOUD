"use client";

import { useInfiniteQuery } from "@tanstack/react-query";
import { HardDrive, LayoutGrid, List, Plus, Search, Star, UploadCloud } from "lucide-react";
import Link from "next/link";
import { useState } from "react";
import { Empty, PageHeader, QueryError } from "@/components/page";
import { useUrlState } from "@/components/range";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input, Select } from "@/components/ui/field";
import { Dialog, DialogContent } from "@/components/ui/overlay";
import { Panel, Skeleton } from "@/components/ui/panel";
import { ProjectFolderCard } from "@/features/settings/connections";
import type { Project } from "@/features/types";
import { CoverArt, ProjectStatusBadge, ProjectUploadDialog } from "@/features/projects/shared";
import { api } from "@/lib/api";
import { formatBytes, formatNumber, formatRelative } from "@/lib/format";
import { useAction } from "@/lib/mutate";
import { can } from "@/lib/perms";
import { keys } from "@/lib/realtime/handlers";
import { cn } from "@/lib/utils";
import { useMe } from "@/providers/app-providers";

interface ProjectPage {
  items: Project[];
  nextOffset: number | null;
}

const SORTS = [
  { value: "recent", label: "ล่าสุด" },
  { value: "oldest", label: "เก่าสุด" },
  { value: "title", label: "ชื่อ A–Z" },
  { value: "size", label: "ขนาดไฟล์" },
];

function FavoriteButton({ project }: { project: Project }) {
  const toggle = useAction((favorite: boolean) => api(`v1/admin/projects/${project.id}`, { method: "PATCH", body: { favorite } }), {
    success: (_r) => (project.favorite ? "เอาออกจากรายการโปรดแล้ว" : "เพิ่มในรายการโปรดแล้ว"),
    invalidate: [keys.projects],
  });
  return (
    <button
      type="button"
      aria-label={project.favorite ? "เอาออกจากรายการโปรด" : "เพิ่มในรายการโปรด"}
      onClick={(e) => {
        e.preventDefault();
        toggle.mutate(!project.favorite);
      }}
      className="grid size-8 place-items-center rounded-[var(--radius-control)] text-muted transition-colors hover:bg-surface-2 hover:text-fg"
    >
      <Star className={cn("size-4", project.favorite && "fill-warning text-warning")} />
    </button>
  );
}

function Meta({ project }: { project: Project }) {
  return (
    <span className="num flex flex-wrap items-center gap-x-2 gap-y-0.5 text-[12px] text-muted">
      <span>{formatNumber(project.sampleCount)} แซมเปิล</span>
      <span aria-hidden>·</span>
      <span>{formatNumber(project.pluginCount)} ปลั๊กอิน</span>
      <span aria-hidden>·</span>
      <span>{formatBytes(project.bytes)}</span>
    </span>
  );
}

function GridCard({ project }: { project: Project }) {
  return (
    <Link
      href={`/projects/${project.id}`}
      className="group flex flex-col overflow-hidden rounded-[var(--radius-panel)] border border-border bg-surface transition-colors hover:border-border-strong"
    >
      <div className="relative aspect-[16/10] overflow-hidden bg-surface-2">
        <CoverArt title={project.title} url={project.coverUrl} className="transition-transform duration-300 group-hover:scale-[1.03]" />
        <div className="absolute top-2 left-2">
          <ProjectStatusBadge status={project.status} />
        </div>
      </div>
      <div className="flex min-w-0 flex-1 flex-col gap-1.5 p-3">
        <div className="flex items-start justify-between gap-2">
          <h3 className="min-w-0 flex-1 truncate text-sm font-semibold text-fg">{project.title}</h3>
          <FavoriteButton project={project} />
        </div>
        <div className="flex flex-wrap items-center gap-1.5">
          {project.category ? <Badge>{project.category}</Badge> : null}
          <Badge tone="primary">FL Studio</Badge>
        </div>
        <div className="mt-auto pt-1.5">
          <Meta project={project} />
        </div>
      </div>
    </Link>
  );
}

function Row({ project }: { project: Project }) {
  return (
    <Link href={`/projects/${project.id}`} className="flex items-center gap-3 px-3 py-2.5 transition-colors hover:bg-surface-2">
      <div className="size-11 shrink-0 overflow-hidden rounded-[8px] bg-surface-2">
        <CoverArt title={project.title} url={project.coverUrl} />
      </div>
      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-2">
          <span className="truncate text-sm font-medium text-fg">{project.title}</span>
          {project.category ? <Badge>{project.category}</Badge> : null}
        </div>
        <Meta project={project} />
      </div>
      <span className="num hidden text-[12px] text-muted sm:block">{formatRelative(project.updatedAt)}</span>
      <ProjectStatusBadge status={project.status} />
      <FavoriteButton project={project} />
    </Link>
  );
}

export default function ProjectsPage() {
  const me = useMe();
  const url = useUrlState();
  const [upload, setUpload] = useState(false);
  const [storage, setStorage] = useState(false);
  const q = url.get("q");
  const category = url.get("category");
  const sort = url.get("sort") || "recent";
  const favorite = url.get("favorite") === "1";
  const view = url.get("view") === "list" ? "list" : "grid";
  const write = can(me, "catalog.write");

  const query = useInfiniteQuery({
    queryKey: [...keys.projects, { q, category, sort, favorite }],
    initialPageParam: 0,
    queryFn: ({ pageParam }) => {
      const params = new URLSearchParams({ sort, offset: String(pageParam) });
      if (q) params.set("q", q);
      if (category) params.set("category", category);
      if (favorite) params.set("favorite", "1");
      return api<ProjectPage>(`v1/admin/projects?${params}`);
    },
    getNextPageParam: (last) => last.nextOffset,
  });

  const items = query.data?.pages.flatMap((p) => p.items) ?? [];

  return (
    <>
      <PageHeader
        title="Project Library"
        description="คลังโปรเจกต์ FL Studio บนคลาวด์ — อัปโหลด ZIP แล้วระบบจะแตกไฟล์ วิเคราะห์แซมเปิลและปลั๊กอินให้อัตโนมัติ"
        actions={
          write ? (
            <div className="flex flex-wrap items-center gap-2">
              <Button variant="secondary" onClick={() => setStorage(true)}>
                <HardDrive /> ตั้งค่าที่เก็บไฟล์
              </Button>
              <Button variant="primary" onClick={() => setUpload(true)}>
                <UploadCloud /> อัปโหลดโปรเจกต์
              </Button>
            </div>
          ) : null
        }
      />

      <div className="mb-4 flex flex-wrap items-center gap-2">
        <div className="relative min-w-52 flex-1">
          <Search className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-subtle" />
          <Input
            aria-label="ค้นหาโปรเจกต์"
            placeholder="ค้นหาชื่อโปรเจกต์…"
            className="pl-9"
            defaultValue={q}
            onChange={(e) => url.set({ q: e.target.value })}
          />
        </div>
        <Input aria-label="หมวดหมู่" placeholder="หมวดหมู่" className="w-40" defaultValue={category} onChange={(e) => url.set({ category: e.target.value })} />
        <Select aria-label="เรียงตาม" className="w-36" value={sort} onChange={(e) => url.set({ sort: e.target.value })}>
          {SORTS.map((s) => (
            <option key={s.value} value={s.value}>
              {s.label}
            </option>
          ))}
        </Select>
        <Button size="sm" variant={favorite ? "primary" : "secondary"} onClick={() => url.set({ favorite: favorite ? null : "1" })}>
          <Star className={cn("size-4", favorite && "fill-current")} /> โปรด
        </Button>
        <div className="flex overflow-hidden rounded-[var(--radius-control)] border border-border">
          <button
            type="button"
            aria-label="มุมมองตาราง"
            onClick={() => url.set({ view: null })}
            className={cn("grid size-9 place-items-center", view === "grid" ? "bg-surface-2 text-fg" : "text-muted hover:text-fg")}
          >
            <LayoutGrid className="size-4" />
          </button>
          <button
            type="button"
            aria-label="มุมมองรายการ"
            onClick={() => url.set({ view: "list" })}
            className={cn("grid size-9 place-items-center border-l border-border", view === "list" ? "bg-surface-2 text-fg" : "text-muted hover:text-fg")}
          >
            <List className="size-4" />
          </button>
        </div>
      </div>

      {query.error ? (
        <Panel>
          <QueryError error={query.error} retry={() => void query.refetch()} />
        </Panel>
      ) : query.isLoading ? (
        view === "grid" ? (
          <div className="grid grid-cols-2 gap-4 lg:grid-cols-3 xl:grid-cols-4">
            {Array.from({ length: 8 }, (_, i) => (
              <Skeleton key={i} className="aspect-[16/10] w-full" />
            ))}
          </div>
        ) : (
          <Skeleton className="h-64 w-full" />
        )
      ) : items.length === 0 ? (
        <Panel>
          <Empty title={q || category || favorite ? "ไม่พบโปรเจกต์ที่ตรงกับตัวกรอง" : "ยังไม่มีโปรเจกต์"} action={write && !(q || category || favorite) ? <Button variant="primary" size="sm" onClick={() => setUpload(true)}><Plus /> อัปโหลดโปรเจกต์แรก</Button> : undefined}>
            {q || category || favorite ? "ลองล้างตัวกรองหรือค้นหาด้วยคำอื่น" : "อัปโหลดไฟล์ .zip ของโปรเจกต์ FL Studio เพื่อเริ่มสร้างคลัง"}
          </Empty>
        </Panel>
      ) : view === "grid" ? (
        <div className="grid grid-cols-2 gap-4 lg:grid-cols-3 xl:grid-cols-4">
          {items.map((p) => (
            <GridCard key={p.id} project={p} />
          ))}
        </div>
      ) : (
        <Panel className="divide-y divide-border">
          {items.map((p) => (
            <Row key={p.id} project={p} />
          ))}
        </Panel>
      )}

      {query.hasNextPage ? (
        <div className="mt-6 grid place-items-center">
          <Button variant="secondary" loading={query.isFetchingNextPage} onClick={() => void query.fetchNextPage()}>
            โหลดเพิ่ม
          </Button>
        </div>
      ) : null}

      <ProjectUploadDialog open={upload} onOpenChange={setUpload} onDone={() => void query.refetch()} />
      <Dialog open={storage} onOpenChange={setStorage}>
        <DialogContent title="ที่เก็บไฟล์โปรเจกต์" description="เลือกโฟลเดอร์ใน Google Drive ที่จะใช้เก็บไฟล์ ZIP ของโปรเจกต์ที่อัปโหลด" wide>
          <ProjectFolderCard editable={write} />
        </DialogContent>
      </Dialog>
    </>
  );
}
