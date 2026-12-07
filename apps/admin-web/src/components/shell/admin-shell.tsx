"use client";

import { useSyncExternalStore } from "react";
import { BrandTheme } from "./brand-theme";
import { Sidebar } from "./sidebar";
import { Topbar } from "./topbar";

const KEY = "r9a.sidebar.collapsed";
const listeners = new Set<() => void>();
const collapsedStore = {
  subscribe(listener: () => void) {
    listeners.add(listener);
    return () => listeners.delete(listener);
  },
  get: () => (typeof localStorage !== "undefined" && localStorage.getItem(KEY) === "1"),
  set(value: boolean) {
    localStorage.setItem(KEY, value ? "1" : "0");
    listeners.forEach((l) => l());
  },
};

export function AdminShell({ children }: { children: React.ReactNode }) {
  const collapsed = useSyncExternalStore(collapsedStore.subscribe, collapsedStore.get, () => false);
  return (
    <div className="flex min-h-dvh bg-bg">
      <a href="#main" className="sr-only z-50 rounded bg-primary px-3 py-2 text-primary-fg focus:not-sr-only focus:fixed focus:top-2 focus:left-2">
        ข้ามไปยังเนื้อหา
      </a>
      <BrandTheme />
      <Sidebar collapsed={collapsed} onToggle={() => collapsedStore.set(!collapsed)} />
      <div className="flex min-w-0 flex-1 flex-col">
        <Topbar />
        <main id="main" className="mx-auto w-full max-w-[1440px] flex-1 px-4 py-6 lg:px-8 lg:py-8">
          {children}
        </main>
      </div>
    </div>
  );
}
