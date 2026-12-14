"use client";

import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { ArrowLeft, Copy, Download, FileAudio, Folder, Music2, Pause, Play, RefreshCw, Share2, Trash2 } from "lucide-react";
import Link from "next/link";
import { useParams, useRouter } from "next/navigation";
import { useEffect, useRef, useState } from "react";
import { toast } from "sonner";
import { useConfirm } from "@/components/confirm";
import { Empty, Mono, QueryError } from "@/components/page";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Tabs, TabsContent, TabsList, Tip } from "@/components/ui/overlay";
import { Panel, PanelHeader, Skeleton } from "@/components/ui/panel";
import type { ProjectAsset, ProjectDetail, ProjectPlugin } from "@/features/types";
import { CoverArt, PluginCard, ProjectStatusBadge, Waveform } from "@/features/projects/shared";
import { api } from "@/lib/api";
import { formatBytes, formatDuration, formatNumber, formatRelative } from "@/lib/format";
import { useAction } from "@/lib/mutate";
import { can } from "@/lib/perms";
import { keys } from "@/lib/realtime/handlers";
import { useMe } from "@/providers/app-providers";

/** One <audio> per page, streaming from the presigned preview URL. */
function usePlayer() {
  const audio = useRef<HTMLAudioElement | null>(null);
  const [playing, setPlaying] = useState<string | null>(null);
  useEffect(() => () => audio.current?.pause(), []);
  return {
    playing,
    toggle(id: string, url: string | null | undefined) {
      if (!url) return;
      audio.current ??= new Audio();
      const a = audio.current;
      if (playing === id) {
        a.pause();
        setPlaying(null);
        return;
      }
      a.src = url;
      a.onended = () => setPlaying(null);
      void a.play().then(() => setPlaying(id)).catch(() => setPlaying(null));
    },
  };
}

function Field({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className="px-4 py-3">
      <p className="text-[12px] text-muted">{label}</p>
      <p className="num mt-0.5 text-sm font-medium text-fg">{children}</p>
    </div>
  );
}

function useAssets(id: string) {
  return useInfiniteQuery({
    queryKey: [...keys.projects, id, "assets"],
    initialPageParam: 0,
    queryFn: ({ pageParam }) => api<{ items: ProjectAsset[]; nextOffset: number | null }>(`v1/admin/projects/${id}/assets?offset=${pageParam}`),
    getNextPageParam: (last) => last.nextOffset,
  });
}

const FILE_ICON: Record<string, React.ReactNode> = {
  sample: <FileAudio className="size-4 text-primary" />,
  preset: <Music2 className="size-4 text-success" />,
  flp: <Folder className="size-4 text-warning" />,
};

export default function ProjectDetailPage() {
  const { id } = useParams<{ id: string }>();
  const me = useMe();
  const router = useRouter();
  const confirm = useConfirm();
  const player = usePlayer();
  const write = can(me, "catalog.write");

  const detailQ = useQuery({ queryKey: [...keys.projects, id, "detail"], queryFn: () => api<ProjectDetail>(`v1/admin/projects/${id}`) });
  const assetsQ = useAssets(id);
  const pluginsQ = useQuery({ queryKey: [...keys.projects, id, "plugins"], queryFn: () => api<{ items: ProjectPlugin[] }>(`v1/admin/projects/${id}/plugins`) });

  const remove = useAction(() => api(`v1/admin/projects/${id}`, { method: "DELETE" }), { success: "ลบโปรเจกต์แล้ว", invalidate: [keys.projects] });
  const retry = useAction(() => api(`v1/admin/projects/${id}/retry`, { method: "POST" }), { success: "ส่งประมวลผลใหม่แล้ว", invalidate: [keys.projects] });
  const share = useAction(() => api<{ url: string }>(`v1/admin/projects/${id}/share`, { method: "POST" }), { success: "สร้างลิงก์แชร์แล้ว", invalidate: [keys.projects] });
  const unshare = useAction(() => api(`v1/admin/projects/${id}/share`, { method: "DELETE" }), { success: "ยกเลิกการแชร์แล้ว", invalidate: [keys.projects] });
  const copyLink = (url: string) => {
    void navigator.clipboard?.writeText(url);
    toast.success("คัดลอกลิงก์แล้ว");
  };

  if (detailQ.error) {
    return (
      <Panel>
        <QueryError error={detailQ.error} retry={() => void detailQ.refetch()} />
      </Panel>
    );
  }
  const project: ProjectDetail | undefined = detailQ.data;
  const assets = assetsQ.data?.pages.flatMap((p) => p.items) ?? [];
  const samples = assets.filter((a) => a.kind === "sample");
  const plugins = pluginsQ.data?.items ?? [];

  return (
    <>
      <Link href="/projects" className="mb-4 inline-flex items-center gap-1.5 text-[13px] text-muted hover:text-fg">
        <ArrowLeft className="size-4" /> กลับไปคลังโปรเจกต์
      </Link>

      {/* Hero */}
      <Panel className="mb-6 overflow-hidden">
        <div className="flex flex-col gap-5 sm:flex-row">
          <div className="aspect-[16/10] w-full shrink-0 overflow-hidden bg-surface-2 sm:aspect-square sm:w-56">
            {project ? <CoverArt title={project.title} url={project.coverUrl} /> : <Skeleton className="size-full" />}
          </div>
          <div className="flex min-w-0 flex-1 flex-col gap-3 p-4 sm:py-5 sm:pr-5 sm:pl-0">
            {project ? (
              <>
                <div className="flex min-w-0 flex-wrap items-center gap-2">
                  <ProjectStatusBadge status={project.status} />
                  {project.category ? <Badge>{project.category}</Badge> : null}
                  <Badge tone="primary">FL Studio</Badge>
                </div>
                <h1 className="text-2xl leading-tight font-semibold tracking-[-0.01em] text-fg">{project.title}</h1>
                <p className="num flex flex-wrap items-center gap-x-2 gap-y-0.5 text-[13px] text-muted">
                  <span>{formatNumber(project.sampleCount)} แซมเปิล</span>
                  <span aria-hidden>·</span>
                  <span>{formatNumber(project.pluginCount)} ปลั๊กอิน</span>
                  <span aria-hidden>·</span>
                  <span>{formatBytes(project.bytes)}</span>
                  <span aria-hidden>·</span>
                  <span>อัปเดต {formatRelative(project.updatedAt)}</span>
                </p>
                {project.status === "failed" && project.error ? (
                  <p className="rounded-[var(--radius-control)] bg-destructive-soft px-3 py-2 text-[13px] text-destructive">{project.error}</p>
                ) : null}
                <div className="mt-auto flex flex-wrap items-center gap-2 pt-2">
                  <Tip label="ต้องใช้ R9CLOUD เวอร์ชันเดสก์ท็อป (เร็วๆ นี้)">
                    <span>
                      <Button variant="primary" disabled>
                        <Music2 /> เปิดใน FL Studio
                      </Button>
                    </span>
                  </Tip>
                  <Button
                    variant="secondary"
                    disabled={!project.downloadUrl}
                    onClick={() => {
                      if (!project.downloadUrl) return;
                      // Drive-backed sources come back as an API path streamed
                      // through the BFF proxy; legacy R2 sources are absolute.
                      const href = /^https?:\/\//.test(project.downloadUrl)
                        ? project.downloadUrl
                        : `/api/core/${project.downloadUrl.replace(/^\/+/, "")}`;
                      window.open(href, "_blank");
                    }}
                  >
                    <Download /> ดาวน์โหลด ZIP
                  </Button>
                  {write && (project.status === "failed" || project.status === "ready") ? (
                    <Button
                      variant="secondary"
                      loading={retry.isPending}
                      onClick={() => retry.mutate(undefined)}
                      title="อ่านไฟล์โปรเจกต์ใหม่: BPM, คีย์, ปลั๊กอิน และแซมเปิล"
                    >
                      <RefreshCw /> {project.status === "failed" ? "ประมวลผลใหม่" : "วิเคราะห์ใหม่"}
                    </Button>
                  ) : null}
                  {write && project.status === "ready" ? (
                    project.shareUrl ? (
                      <>
                        <Button variant="secondary" onClick={() => copyLink(project.shareUrl!)}>
                          <Copy /> คัดลอกลิงก์แชร์
                        </Button>
                        <Button variant="ghost" loading={unshare.isPending} onClick={() => unshare.mutate(undefined)}>
                          ยกเลิกแชร์
                        </Button>
                      </>
                    ) : (
                      <Button variant="secondary" loading={share.isPending} onClick={() => share.mutate(undefined, { onSuccess: (r) => copyLink(r.url) })}>
                        <Share2 /> แชร์ลิงก์
                      </Button>
                    )
                  ) : null}
                  {write ? (
                    <Button
                      variant="ghost"
                      className="text-destructive"
                      onClick={() =>
                        confirm.ask({ title: `ลบ “${project.title}”`, description: "ลบโปรเจกต์นี้พร้อมไฟล์ที่แตกไว้ทั้งหมด การลบย้อนกลับไม่ได้", confirmLabel: "ลบโปรเจกต์", destructive: true }, () =>
                          remove.mutateAsync(undefined).then(() => router.push("/projects")),
                        )
                      }
                    >
                      <Trash2 /> ลบ
                    </Button>
                  ) : null}
                </div>
              </>
            ) : (
              <div className="grid gap-3">
                <Skeleton className="h-6 w-24" />
                <Skeleton className="h-8 w-64" />
                <Skeleton className="h-4 w-48" />
              </div>
            )}
          </div>
        </div>
      </Panel>

      <Tabs defaultValue="overview">
        <TabsList
          items={[
            { value: "overview", label: "ภาพรวม" },
            { value: "samples", label: "แซมเปิล", count: project?.sampleCount },
            { value: "plugins", label: "ปลั๊กอิน", count: project?.pluginCount },
            { value: "files", label: "ไฟล์ทั้งหมด", count: project?.assetCount },
          ]}
        />

        {/* Overview */}
        <TabsContent value="overview" className="pt-5">
          <Panel>
            <PanelHeader title="รายละเอียดโปรเจกต์" />
            {project ? (
              <div className="grid grid-cols-2 divide-x divide-y divide-border sm:grid-cols-3 [&>*]:border-border">
                <Field label="DAW">FL Studio {project.dawVersion || ""}</Field>
                <Field label="BPM">{project.bpm ? Math.round(project.bpm * 100) / 100 : "—"}</Field>
                <Field label="Key">{project.key ?? "—"}</Field>
                <Field label="แซมเปิล">{formatNumber(project.sampleCount)}</Field>
                <Field label="ปลั๊กอิน">{formatNumber(project.pluginCount)}</Field>
                <Field label="ไฟล์ทั้งหมด">{formatNumber(project.assetCount)}</Field>
                <Field label="ขนาด">{formatBytes(project.bytes)}</Field>
                <Field label="หมวดหมู่">{project.category || "—"}</Field>
                <Field label="อัปโหลดเมื่อ">{formatRelative(project.createdAt)}</Field>
              </div>
            ) : (
              <Skeleton className="h-40" />
            )}
          </Panel>
          {project && project.status === "ready" && !project.key ? (
            <p className="mt-3 text-[13px] text-muted">BPM อ่านจากไฟล์ .flp · Key คำนวณจากโน้ตใน pattern — ถ้ายังว่าง กด “วิเคราะห์ใหม่” หรือโปรเจกต์มีโน้ตไม่พอให้ระบุคีย์</p>
          ) : null}
        </TabsContent>

        {/* Samples */}
        <TabsContent value="samples" className="pt-5">
          <Panel>
            <PanelHeader title="แซมเปิลในโปรเจกต์" description={project?.status === "processing" ? "กำลังประมวลผล…" : undefined} />
            {assetsQ.isLoading ? (
              <Skeleton className="h-64" />
            ) : samples.length === 0 ? (
              <Empty title="ยังไม่มีแซมเปิล">{project?.status === "processing" ? "ระบบกำลังแตกไฟล์และวิเคราะห์เสียง" : "โปรเจกต์นี้ไม่มีไฟล์เสียงที่แตกออกมา"}</Empty>
            ) : (
              <ul className="divide-y divide-border">
                {samples.map((a) => {
                  const active = player.playing === a.id;
                  return (
                    <li key={a.id} className="flex items-center gap-3 px-3 py-2.5">
                      <Button
                        size="icon-sm"
                        variant={active ? "primary" : "secondary"}
                        disabled={!a.previewUrl}
                        aria-label={active ? "หยุด" : "เล่น"}
                        onClick={() => player.toggle(a.id, a.previewUrl)}
                      >
                        {active ? <Pause /> : <Play />}
                      </Button>
                      <div className="hidden h-8 w-28 shrink-0 sm:block md:w-40">
                        <Waveform data={a.waveform} active={active} className="h-full" />
                      </div>
                      <div className="min-w-0 flex-1">
                        <p className="truncate text-[13px] font-medium text-fg">{a.filename}</p>
                        <div className="flex flex-wrap items-center gap-1.5 pt-0.5">
                          {a.instrument ? <Badge>{a.instrument}</Badge> : null}
                          {a.soundTypes.slice(0, 3).map((t) => (
                            <Badge key={t} tone="primary">
                              {t}
                            </Badge>
                          ))}
                        </div>
                      </div>
                      <span className="num hidden w-14 text-right text-[12px] text-muted lg:block" title="BPM">{a.bpm ? `${Math.round(a.bpm)} BPM` : "—"}</span>
                      <span className="num hidden w-16 text-right text-[12px] text-muted lg:block" title="Key">{a.key ?? "—"}</span>
                      <span className="num hidden text-[12px] text-muted sm:block">{a.duration ? formatDuration(a.duration * 1000) : "—"}</span>
                      <span className="num hidden text-[12px] text-muted md:block">{formatBytes(a.bytes)}</span>
                      {a.previewUrl ? (
                        <a href={a.previewUrl} download className="grid size-8 place-items-center rounded-[var(--radius-control)] text-muted hover:bg-surface-2 hover:text-fg" aria-label="ดาวน์โหลดแซมเปิล">
                          <Download className="size-4" />
                        </a>
                      ) : null}
                    </li>
                  );
                })}
              </ul>
            )}
            {assetsQ.hasNextPage ? (
              <div className="border-t border-border p-3 text-center">
                <Button size="sm" variant="ghost" loading={assetsQ.isFetchingNextPage} onClick={() => void assetsQ.fetchNextPage()}>
                  โหลดเพิ่ม
                </Button>
              </div>
            ) : null}
          </Panel>
        </TabsContent>

        {/* Plugins */}
        <TabsContent value="plugins" className="pt-5">
          {pluginsQ.isLoading ? (
            <Skeleton className="h-40" />
          ) : plugins.length === 0 ? (
            <Panel>
              <Empty title="ไม่พบปลั๊กอิน">ไม่พบปลั๊กอินในไฟล์ .flp — ลองกด “วิเคราะห์ใหม่”</Empty>
            </Panel>
          ) : (
            <div className="space-y-6">
              {(["instrument", "effect"] as const).map((kind) => {
                const group = plugins.filter((p) => (kind === "instrument" ? p.kind === "instrument" : p.kind !== "instrument"));
                if (group.length === 0) return null;
                return (
                  <section key={kind}>
                    <h3 className="mb-3 text-[13px] font-semibold text-muted">
                      {kind === "instrument" ? "เครื่องดนตรี" : "เอฟเฟกต์"} <span className="num">({group.length})</span>
                    </h3>
                    <div className="grid grid-cols-2 gap-3 md:grid-cols-3 lg:grid-cols-4 xl:grid-cols-5">
                      {group.map((p) => (
                        <PluginCard key={p.pluginKey} plugin={p} canUpload={write} onUploaded={() => void pluginsQ.refetch()} />
                      ))}
                    </div>
                  </section>
                );
              })}
            </div>
          )}
        </TabsContent>

        {/* Files */}
        <TabsContent value="files" className="pt-5">
          <Panel>
            <PanelHeader title="ไฟล์ทั้งหมด" />
            {assetsQ.isLoading ? (
              <Skeleton className="h-64" />
            ) : assets.length === 0 ? (
              <Empty title="ยังไม่มีไฟล์">{project?.status === "processing" ? "กำลังแตกไฟล์" : "ไม่มีไฟล์ในโปรเจกต์"}</Empty>
            ) : (
              <ul className="divide-y divide-border">
                {assets.map((a) => (
                  <li key={a.id} className="flex items-center gap-3 px-3 py-2">
                    <span className="grid size-5 shrink-0 place-items-center">{FILE_ICON[a.kind] ?? <Folder className="size-4 text-subtle" />}</span>
                    <div className="min-w-0 flex-1">
                      <p className="truncate text-[13px] text-fg">{a.filename}</p>
                      {a.folderPath ? <Mono className="truncate">{a.folderPath}</Mono> : null}
                    </div>
                    {a.plugin ? <Badge tone="primary">{a.plugin}</Badge> : null}
                    <span className="num text-[12px] text-muted">{formatBytes(a.bytes)}</span>
                  </li>
                ))}
              </ul>
            )}
            {assetsQ.hasNextPage ? (
              <div className="border-t border-border p-3 text-center">
                <Button size="sm" variant="ghost" loading={assetsQ.isFetchingNextPage} onClick={() => void assetsQ.fetchNextPage()}>
                  โหลดเพิ่ม
                </Button>
              </div>
            ) : null}
          </Panel>
        </TabsContent>
      </Tabs>

      {confirm.dialog}
    </>
  );
}
