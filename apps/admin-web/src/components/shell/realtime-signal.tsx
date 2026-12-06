"use client";

import { useEffect, useState } from "react";
import { useRealtime } from "@/providers/app-providers";
import { formatRelative } from "@/lib/format";
import { cn } from "@/lib/utils";
import { Tip } from "../ui/overlay";

const LABEL = {
  connecting: "กำลังเชื่อมต่อ",
  live: "เรียลไทม์",
  reconnecting: "กำลังเชื่อมต่อใหม่",
  polling: "สำรอง: ดึงข้อมูลทุก 15 วินาที",
  offline: "ออฟไลน์",
} as const;

/**
 * The console's one signature element: five level bars that kick on every
 * event. Colour and label carry the connection state.
 */
export function RealtimeSignal() {
  const { status, lastEventAt, pulse } = useRealtime();
  const [active, setActive] = useState(-1);
  useEffect(() => {
    if (pulse === 0) return;
    const start = setTimeout(() => setActive(pulse % 5), 0);
    const end = setTimeout(() => setActive(-1), 700);
    return () => {
      clearTimeout(start);
      clearTimeout(end);
    };
  }, [pulse]);
  const tone = status === "live" ? "bg-success" : status === "offline" ? "bg-destructive" : "bg-warning";
  const label = LABEL[status];
  return (
    <Tip label={lastEventAt ? `${label} · เหตุการณ์ล่าสุด ${formatRelative(lastEventAt)}` : label} side="bottom">
      <div role="status" aria-live="polite" className="flex h-8 items-center gap-2 rounded-[var(--radius-control)] border border-border px-2.5" tabIndex={0}>
        <span className="flex h-3.5 items-end gap-[2px]" aria-hidden>
          {[0.55, 0.8, 1, 0.7, 0.45].map((h, i) => (
            <span key={i} className={cn("signal-bar w-[3px] rounded-[1px]", tone)} data-active={active === i || (active >= 0 && Math.abs(active - i) === 1)} style={{ height: `${h * 100}%` }} />
          ))}
        </span>
        <span className="hidden text-[12px] text-muted sm:inline">{label}</span>
      </div>
    </Tip>
  );
}
