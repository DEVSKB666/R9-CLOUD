import { cn } from "@/lib/utils";

export type Tone = "neutral" | "primary" | "success" | "warning" | "destructive";

const tones: Record<Tone, string> = {
  neutral: "bg-surface-2 text-muted",
  primary: "bg-primary-soft text-primary",
  success: "bg-success-soft text-success",
  warning: "bg-warning-soft text-warning",
  destructive: "bg-destructive-soft text-destructive",
};

export function Badge({ tone = "neutral", className, children }: { tone?: Tone; className?: string; children: React.ReactNode }) {
  return <span className={cn("inline-flex h-6 items-center gap-1.5 rounded-[5px] px-2 text-[12px] font-medium whitespace-nowrap", tones[tone], className)}>{children}</span>;
}

const dots: Record<Tone, string> = {
  neutral: "bg-subtle",
  primary: "bg-primary",
  success: "bg-success",
  warning: "bg-warning",
  destructive: "bg-destructive",
};

/** Status with a shape-independent label: colour is never the only signal. */
export function StatusBadge({ tone, label }: { tone: Tone; label: string }) {
  return (
    <Badge tone={tone}>
      <span className={cn("size-1.5 rounded-full", dots[tone])} aria-hidden />
      {label}
    </Badge>
  );
}

const SERVICE: Record<string, { tone: Tone; label: string }> = {
  operational: { tone: "success", label: "ทำงานปกติ" },
  degraded: { tone: "warning", label: "ประสิทธิภาพลดลง" },
  offline: { tone: "destructive", label: "ออฟไลน์" },
  maintenance: { tone: "primary", label: "ปิดปรับปรุง" },
  unknown: { tone: "neutral", label: "ไม่ทราบสถานะ" },
};

export function ServiceStatus({ status }: { status: string }) {
  const s = SERVICE[status] ?? SERVICE.unknown!;
  return <StatusBadge tone={s.tone} label={s.label} />;
}
