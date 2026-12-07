"use client";

import { AlertTriangle, Lock, RefreshCw } from "lucide-react";
import { usePathname } from "next/navigation";
import { Component, type ErrorInfo, type ReactNode } from "react";
import { ApiError } from "@/lib/api";
import { change, formatPercent } from "@/lib/format";
import { cn } from "@/lib/utils";
import { Button } from "./ui/button";
import { PageGlyph } from "./system-icons";
import { Skeleton } from "./ui/panel";

export function PageHeader({ title, description, actions }: { title: string; description?: ReactNode; actions?: ReactNode }) {
  const pathname = usePathname();
  return (
    <div className="mb-6 flex flex-wrap items-end justify-between gap-4">
      <div className="flex min-w-0 items-center gap-3.5">
        <PageGlyph pathname={pathname} size={42} />
        <div className="min-w-0">
          <h1 className="text-[22px] leading-tight font-semibold tracking-[-0.01em] text-fg">{title}</h1>
          {description ? <p className="mt-1 max-w-[70ch] text-sm text-muted">{description}</p> : null}
        </div>
      </div>
      {actions ? <div className="flex flex-wrap items-center gap-2">{actions}</div> : null}
    </div>
  );
}

/** A headline number with the previous period. Missing data shows a dash, never zero. */
export function Stat({ label, value, previous, hint, tone, loading, icon, footer }: { label: string; value: ReactNode; previous?: { current: number; previous: number }; hint?: ReactNode; tone?: "warning" | "destructive"; loading?: boolean; icon?: ReactNode; footer?: ReactNode }) {
  const delta = previous ? change(previous.current, previous.previous) : undefined;
  return (
    <div className="min-w-0 px-4 py-3.5">
      <p className="flex items-center gap-1.5 truncate text-[13px] text-muted">
        {icon ? <span className="grid size-5 shrink-0 place-items-center text-subtle [&_svg]:size-4" aria-hidden>{icon}</span> : null}
        <span className="truncate">{label}</span>
      </p>
      {loading ? (
        <Skeleton className="mt-2 h-7 w-20" />
      ) : (
        <p className={cn("num mt-1 text-[26px] leading-tight font-semibold tracking-[-0.02em]", tone === "warning" && "text-warning", tone === "destructive" && "text-destructive")}>{value}</p>
      )}
      <p className="num mt-1 min-h-5 text-[12px] text-muted">
        {delta === undefined ? hint : delta === null ? "ไม่มีข้อมูลช่วงก่อนหน้า" : `${delta >= 0 ? "+" : ""}${formatPercent(delta)} จากช่วงก่อน`}
      </p>
      {footer ? <div className="mt-2">{footer}</div> : null}
    </div>
  );
}

export function StatRow({ children, className }: { children: ReactNode; className?: string }) {
  return <div className={cn("grid grid-cols-2 divide-border rounded-[var(--radius-panel)] border border-border bg-surface md:grid-cols-4 [&>*]:border-border max-md:[&>*:nth-child(n+3)]:border-t md:divide-x", className)}>{children}</div>;
}

export function Empty({ title, children, action }: { title: string; children?: ReactNode; action?: ReactNode }) {
  return (
    <div className="grid justify-items-center gap-2 px-6 py-12 text-center">
      <p className="text-sm font-medium text-fg">{title}</p>
      {children ? <p className="max-w-[52ch] text-[13px] text-muted">{children}</p> : null}
      {action}
    </div>
  );
}

/** Error and permission states for a query, with retry. */
export function QueryError({ error, retry }: { error: unknown; retry?: () => void }) {
  if (error instanceof ApiError && error.forbidden) {
    return (
      <div className="flex items-center gap-3 px-4 py-6 text-[13px] text-muted">
        <Lock className="size-4 shrink-0" />
        {error.code === "MFA_REQUIRED" ? "ต้องยืนยันตัวตนสองขั้นตอน (MFA) ก่อนดูส่วนนี้ ไปที่ ความปลอดภัย > MFA" : "บทบาทของคุณไม่มีสิทธิ์ดูส่วนนี้"}
      </div>
    );
  }
  const message = error instanceof Error ? error.message : "โหลดข้อมูลไม่สำเร็จ";
  return (
    <div className="flex flex-wrap items-center gap-3 px-4 py-6 text-[13px]">
      <AlertTriangle className="size-4 shrink-0 text-destructive" />
      <span className="text-fg">{message}</span>
      {retry ? (
        <Button size="sm" variant="ghost" onClick={retry}>
          <RefreshCw /> ลองอีกครั้ง
        </Button>
      ) : null}
    </div>
  );
}

/** Keeps one broken widget from taking the page down. */
export class WidgetBoundary extends Component<{ children: ReactNode; name: string }, { error: Error | null }> {
  override state = { error: null as Error | null };
  static getDerivedStateFromError(error: Error) {
    return { error };
  }
  override componentDidCatch(error: Error, info: ErrorInfo) {
    console.error(`Widget ${this.props.name} failed`, error, info.componentStack);
  }
  override render() {
    if (this.state.error) return <QueryError error={new Error(`ส่วน ${this.props.name} แสดงผลไม่ได้`)} retry={() => this.setState({ error: null })} />;
    return this.props.children;
  }
}

export function Mono({ children, className }: { children: ReactNode; className?: string }) {
  return <span className={cn("font-mono text-[12px] text-muted", className)}>{children}</span>;
}
