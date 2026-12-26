"use client";

import { useQuery } from "@tanstack/react-query";
import { ChevronLeft, ChevronRight, Music } from "lucide-react";
import { useState } from "react";
import { PageHeader, QueryError } from "@/components/page";
import { StatusBadge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Panel, PanelHeader, Skeleton } from "@/components/ui/panel";
import { api } from "@/lib/api";

interface DownloadLog {
  id: number;
  user_id: string;
  user_email: string;
  track_title: string;
  artist: string;
  service: string;
  quality: string;
  source_url: string;
  status: string;
  error_message: string;
  file_format: string;
  file_size_bytes: number;
  duration_ms: number;
  created_at: number;
  completed_at: number;
}

interface LogsResponse {
  logs: DownloadLog[];
  total: number;
}

const PAGE_SIZE = 25;

function formatBytes(bytes: number): string {
  if (bytes === 0) return "-";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function formatDate(ts: number): string {
  if (!ts) return "-";
  return new Date(ts).toLocaleString("th-TH", {
    year: "numeric",
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

function statusVariant(s: string): "success" | "danger" | "warning" | "default" {
  if (s === "completed") return "success";
  if (s === "failed") return "danger";
  if (s === "started") return "warning";
  return "default";
}

function statusLabel(s: string): string {
  if (s === "completed") return "สำเร็จ";
  if (s === "failed") return "ล้มเหลว";
  if (s === "started") return "กำลังโหลด";
  return s;
}

export default function DownloadLogsPage() {
  const [page, setPage] = useState(0);

  const { data, isLoading, error } = useQuery({
    queryKey: ["download-logs", page],
    queryFn: () =>
      api<LogsResponse>(`/v1/admin/download-logs?limit=${PAGE_SIZE}&offset=${page * PAGE_SIZE}`),
  });

  const logs = data?.logs ?? [];
  const total = data?.total ?? 0;
  const totalPages = Math.ceil(total / PAGE_SIZE);

  return (
    <>
      <PageHeader title="ประวัติดาวน์โหลด" />
      <Panel>
        <PanelHeader>
          <div className="flex items-center justify-between w-full">
            <span className="text-sm text-zinc-500">
              ทั้งหมด {total.toLocaleString()} รายการ
            </span>
            <div className="flex items-center gap-2">
              <Button
                size="sm"
                variant="ghost"
                disabled={page === 0}
                onClick={() => setPage((p) => Math.max(0, p - 1))}
              >
                <ChevronLeft className="h-4 w-4" />
              </Button>
              <span className="text-sm text-zinc-500">
                {page + 1} / {Math.max(1, totalPages)}
              </span>
              <Button
                size="sm"
                variant="ghost"
                disabled={page >= totalPages - 1}
                onClick={() => setPage((p) => p + 1)}
              >
                <ChevronRight className="h-4 w-4" />
              </Button>
            </div>
          </div>
        </PanelHeader>

        {isLoading && <Skeleton className="h-64" />}
        {error && <QueryError error={error} />}

        {!isLoading && !error && (
          <div className="overflow-x-auto">
            <table className="w-full text-sm">
              <thead>
                <tr className="border-b border-zinc-200 dark:border-zinc-700 text-left">
                  <th className="py-2 px-3 font-medium">เพลง</th>
                  <th className="py-2 px-3 font-medium">ศิลปิน</th>
                  <th className="py-2 px-3 font-medium">ผู้ใช้</th>
                  <th className="py-2 px-3 font-medium">Service</th>
                  <th className="py-2 px-3 font-medium">คุณภาพ</th>
                  <th className="py-2 px-3 font-medium">สถานะ</th>
                  <th className="py-2 px-3 font-medium">ไฟล์</th>
                  <th className="py-2 px-3 font-medium">ขนาด</th>
                  <th className="py-2 px-3 font-medium">เวลา</th>
                </tr>
              </thead>
              <tbody>
                {logs.length === 0 && (
                  <tr>
                    <td colSpan={9} className="py-12 text-center text-zinc-400">
                      <Music className="h-8 w-8 mx-auto mb-2 opacity-40" />
                      ยังไม่มีประวัติดาวน์โหลด
                    </td>
                  </tr>
                )}
                {logs.map((log) => (
                  <tr
                    key={log.id}
                    className="border-b border-zinc-100 dark:border-zinc-800 hover:bg-zinc-50 dark:hover:bg-zinc-800/50"
                  >
                    <td className="py-2 px-3 max-w-[200px] truncate" title={log.track_title}>
                      {log.track_title || "-"}
                    </td>
                    <td className="py-2 px-3 max-w-[150px] truncate" title={log.artist}>
                      {log.artist || "-"}
                    </td>
                    <td className="py-2 px-3 max-w-[180px] truncate" title={log.user_email}>
                      {log.user_email || log.user_id.slice(0, 8)}
                    </td>
                    <td className="py-2 px-3 capitalize">{log.service || "-"}</td>
                    <td className="py-2 px-3">{log.quality || "-"}</td>
                    <td className="py-2 px-3">
                      <StatusBadge variant={statusVariant(log.status)}>
                        {statusLabel(log.status)}
                      </StatusBadge>
                    </td>
                    <td className="py-2 px-3 uppercase">{log.file_format || "-"}</td>
                    <td className="py-2 px-3">{formatBytes(log.file_size_bytes)}</td>
                    <td className="py-2 px-3 whitespace-nowrap">{formatDate(log.created_at)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}

        {logs.some((l) => l.status === "failed" && l.error_message) && (
          <div className="p-3 border-t border-zinc-200 dark:border-zinc-700">
            <details className="text-sm">
              <summary className="cursor-pointer text-zinc-500 hover:text-zinc-700 dark:hover:text-zinc-300">
                ดู error messages
              </summary>
              <div className="mt-2 space-y-1">
                {logs
                  .filter((l) => l.status === "failed" && l.error_message)
                  .map((l) => (
                    <div key={l.id} className="text-xs text-red-500 dark:text-red-400 font-mono">
                      #{l.id} {l.track_title}: {l.error_message}
                    </div>
                  ))}
              </div>
            </details>
          </div>
        )}
      </Panel>
    </>
  );
}
