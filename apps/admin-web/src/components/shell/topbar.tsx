"use client";

import { useQuery } from "@tanstack/react-query";
import { Bell, LogOut, Menu as MenuIcon, Monitor, Moon, ShieldCheck, Sun, X } from "lucide-react";
import Link from "next/link";
import { usePathname, useRouter } from "next/navigation";
import { useTheme } from "next-themes";
import { Dialog as D } from "radix-ui";
import { useState } from "react";
import { api, signOut } from "@/lib/api";
import { ROLE_LABELS } from "@/lib/perms";
import { keys } from "@/lib/realtime/handlers";
import { useMe } from "@/providers/app-providers";
import { Button } from "../ui/button";
import { Menu, MenuContent, MenuItem, MenuLabel, MenuSeparator, MenuTrigger } from "../ui/overlay";
import { CommandPalette } from "./command-palette";
import { titleFor } from "./nav";
import { RealtimeSignal } from "./realtime-signal";
import { NavList } from "./sidebar";

function NotificationBell() {
  const unread = useQuery({
    queryKey: [...keys.notifications, "unread"],
    queryFn: () => api<{ unread: number }>("v1/admin/notifications?limit=1"),
    refetchInterval: 120_000,
  });
  const count = unread.data?.unread ?? 0;
  return (
    <Link href="/notifications" className="relative grid size-8 place-items-center rounded-[var(--radius-control)] text-muted hover:bg-surface-2 hover:text-fg" aria-label={count ? `การแจ้งเตือน ยังไม่อ่าน ${count} รายการ` : "การแจ้งเตือน"}>
      <Bell className="size-4" />
      {count ? <span className="num absolute -top-0.5 -right-0.5 grid h-4 min-w-4 place-items-center rounded-full bg-destructive px-1 text-[10px] font-semibold text-white">{count > 99 ? "99+" : count}</span> : null}
    </Link>
  );
}

function ProfileMenu() {
  const me = useMe();
  const { theme, setTheme } = useTheme();
  const router = useRouter();
  if (!me) return null;
  const initials = me.email.slice(0, 2).toUpperCase();
  return (
    <Menu>
      <MenuTrigger asChild>
        <button type="button" className="grid size-8 place-items-center rounded-full bg-primary-soft text-[12px] font-semibold text-primary" aria-label="บัญชีของฉัน">
          {initials}
        </button>
      </MenuTrigger>
      <MenuContent>
        <MenuLabel>
          <span className="block truncate text-[13px] text-fg">{me.email}</span>
          <span className="block">
            {ROLE_LABELS[me.role] ?? me.role}
            {me.mfa.verified ? " · ยืนยัน MFA แล้ว" : ""}
          </span>
        </MenuLabel>
        <MenuSeparator />
        <MenuItem onSelect={() => setTheme("dark")}>
          <Moon /> ธีมมืด {theme === "dark" ? "(ใช้อยู่)" : ""}
        </MenuItem>
        <MenuItem onSelect={() => setTheme("light")}>
          <Sun /> ธีมสว่าง {theme === "light" ? "(ใช้อยู่)" : ""}
        </MenuItem>
        <MenuItem onSelect={() => setTheme("system")}>
          <Monitor /> ตามระบบ {theme === "system" ? "(ใช้อยู่)" : ""}
        </MenuItem>
        <MenuSeparator />
        <MenuItem onSelect={() => router.push("/security?tab=mfa")}>
          <ShieldCheck /> ความปลอดภัยของบัญชี
        </MenuItem>
        <MenuItem destructive onSelect={() => void signOut()}>
          <LogOut /> ออกจากระบบ
        </MenuItem>
      </MenuContent>
    </Menu>
  );
}

function MobileNav() {
  const [open, setOpen] = useState(false);
  return (
    <D.Root open={open} onOpenChange={setOpen}>
      <D.Trigger asChild>
        <Button variant="ghost" size="icon-sm" className="lg:hidden" aria-label="เปิดเมนู">
          <MenuIcon />
        </Button>
      </D.Trigger>
      <D.Portal>
        <D.Overlay className="fixed inset-0 z-40 bg-black/60 lg:hidden" />
        <D.Content className="fixed inset-y-0 left-0 z-50 flex w-72 flex-col border-r border-border bg-bg lg:hidden">
          <div className="flex h-14 items-center justify-between border-b border-border px-4">
            <D.Title className="text-sm font-semibold">R9-CLOUD Admin</D.Title>
            <D.Description className="sr-only">เมนูหลัก</D.Description>
            <D.Close className="rounded-[var(--radius-control)] p-1 text-muted hover:text-fg" aria-label="ปิดเมนู">
              <X className="size-4" />
            </D.Close>
          </div>
          <div className="flex-1 overflow-y-auto p-3">
            <NavList onNavigate={() => setOpen(false)} />
          </div>
        </D.Content>
      </D.Portal>
    </D.Root>
  );
}

export function Topbar() {
  const pathname = usePathname();
  const section = titleFor(pathname);
  return (
    <header className="sticky top-0 z-30 flex h-14 items-center gap-3 border-b border-border bg-bg/95 px-4 backdrop-blur-none lg:px-6">
      <MobileNav />
      <nav aria-label="Breadcrumb" className="hidden min-w-0 items-center gap-1.5 text-[13px] md:flex">
        <Link href="/" className="text-muted hover:text-fg">
          Admin
        </Link>
        <span className="text-subtle" aria-hidden>
          /
        </span>
        <span className="truncate text-fg" aria-current="page">
          {section}
        </span>
      </nav>
      <div className="flex flex-1 justify-center px-2">
        <CommandPalette />
      </div>
      <div className="flex items-center gap-2">
        <RealtimeSignal />
        <NotificationBell />
        <ProfileMenu />
      </div>
    </header>
  );
}
