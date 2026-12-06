"use client";

import { usePathname, useRouter, useSearchParams } from "next/navigation";
import { useState } from "react";
import { Select } from "./ui/field";

const DAY = 86_400_000;
export const RANGES = [
  { value: "1", label: "24 ชั่วโมง" },
  { value: "7", label: "7 วัน" },
  { value: "30", label: "30 วัน" },
  { value: "90", label: "90 วัน" },
] as const;

/** Date range kept in the URL (?days=) so views are shareable. Aligned to whole days for days ≥ 7. */
export function useRange(defaultDays = 7) {
  const params = useSearchParams();
  const raw = Number(params.get("days") ?? defaultDays);
  const days = [1, 7, 30, 90].includes(raw) ? raw : defaultDays;
  // Pinned at mount so the query key (and the range) stay stable across renders.
  const [now] = useState(() => Date.now());
  const to = days >= 7 ? (Math.floor(now / DAY) + 1) * DAY : Math.ceil(now / 60_000) * 60_000;
  return { days, from: to - days * DAY, to };
}

export function RangeSelect({ defaultDays = 7 }: { defaultDays?: number }) {
  const { days } = useRange(defaultDays);
  const router = useRouter();
  const pathname = usePathname();
  const params = useSearchParams();
  return (
    <Select
      aria-label="ช่วงเวลา"
      className="w-36"
      value={String(days)}
      onChange={(e) => {
        const next = new URLSearchParams(params);
        next.set("days", e.target.value);
        router.replace(`${pathname}?${next}`);
      }}
    >
      {RANGES.map((r) => (
        <option key={r.value} value={r.value}>
          {r.label}
        </option>
      ))}
    </Select>
  );
}

/** URL-backed query parameter state for tables and filters. */
export function useUrlState() {
  const params = useSearchParams();
  const router = useRouter();
  const pathname = usePathname();
  return {
    get: (key: string) => params.get(key) ?? "",
    set(values: Record<string, string | null>) {
      const next = new URLSearchParams(params);
      for (const [k, v] of Object.entries(values)) {
        if (v === null || v === "") next.delete(k);
        else next.set(k, v);
      }
      const q = next.toString();
      router.replace(q ? `${pathname}?${q}` : pathname, { scroll: false });
    },
  };
}
