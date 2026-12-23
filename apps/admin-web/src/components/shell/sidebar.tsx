"use client";

import Link from "next/link";
import { usePathname } from "next/navigation";
import { PanelLeftClose, PanelLeftOpen } from "lucide-react";
import { useMe } from "@/providers/app-providers";
import { cn } from "@/lib/utils";
import { Tip } from "../ui/overlay";
import { visibleNav } from "./nav";

export function isActive(pathname: string, href: string) {
  return href === "/" ? pathname === "/" : pathname === href || pathname.startsWith(`${href}/`);
}

export function NavList({ collapsed, onNavigate }: { collapsed?: boolean; onNavigate?: () => void }) {
  const me = useMe();
  const pathname = usePathname();
  if (!me) return null;
  return (
    <nav aria-label="เมนูหลัก" className="grid gap-5">
      {visibleNav(me).map((group) => (
        <div key={group.label} className="grid gap-0.5">
          {collapsed ? <div className="mx-auto mb-1 h-px w-5 bg-border" aria-hidden /> : <p className="px-2.5 pb-1 text-[12px] text-subtle">{group.label}</p>}
          {group.items.map((item) => {
            const active = isActive(pathname, item.href);
            const link = (
              <Link
                key={item.href}
                href={item.href}
                onClick={onNavigate}
                aria-current={active ? "page" : undefined}
                className={cn(
                  "flex h-8 items-center gap-2.5 rounded-[var(--radius-control)] px-2.5 text-[13px] transition-colors",
                  active ? "bg-primary-soft font-medium text-fg" : "text-muted hover:bg-surface-2 hover:text-fg",
                  collapsed && "justify-center px-0",
                )}
              >
                <item.icon className={cn("size-4 shrink-0", active && "text-primary")} aria-hidden />
                {collapsed ? <span className="sr-only">{item.label}</span> : <span className="truncate">{item.label}</span>}
              </Link>
            );
            return collapsed ? (
              <Tip key={item.href} label={item.label} side="right">
                {link}
              </Tip>
            ) : (
              link
            );
          })}
        </div>
      ))}
    </nav>
  );
}

export function Sidebar({ collapsed, onToggle }: { collapsed: boolean; onToggle: () => void }) {
  const me = useMe();
  const siteName = me?.branding?.productName?.trim() || me?.siteName?.trim() || "R9-CLOUD";
  return (
    <aside className={cn("sticky top-0 hidden h-dvh shrink-0 flex-col border-r border-border bg-bg lg:flex", collapsed ? "w-16" : "w-60")}>
      <div className={cn("flex h-14 items-center gap-2.5 border-b border-border px-4", collapsed && "justify-center px-0")}>
        {/* eslint-disable-next-line @next/next/no-img-element */}
        <img src="/brand/r9-mark.webp" alt={collapsed ? siteName : ""} className="size-7 shrink-0 rounded-[6px]" />
        {collapsed ? null : (
          <div className="min-w-0 leading-tight">
            <p className="truncate text-sm font-semibold" title={siteName}>{siteName}</p>
            <p className="text-[12px] text-muted">Admin Center</p>
          </div>
        )}
      </div>
      <div className={cn("min-h-0 flex-1 overflow-y-auto py-4", collapsed ? "px-2" : "px-3")}>
        <NavList collapsed={collapsed} />
      </div>
      <div className={cn("border-t border-border p-2", collapsed && "flex justify-center")}>
        <button
          type="button"
          onClick={onToggle}
          className="flex h-8 w-full items-center gap-2 rounded-[var(--radius-control)] px-2.5 text-[13px] text-muted hover:bg-surface-2 hover:text-fg"
          aria-label={collapsed ? "ขยายเมนู" : "ย่อเมนู"}
        >
          {collapsed ? <PanelLeftOpen className="size-4" /> : <PanelLeftClose className="size-4" />}
          {collapsed ? null : "ย่อเมนู"}
        </button>
      </div>
    </aside>
  );
}
