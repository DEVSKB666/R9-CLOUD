"use client";

import { Command } from "cmdk";
import { Dialog as D } from "radix-ui";
import { Search } from "lucide-react";
import { useRouter } from "next/navigation";
import { useEffect, useState } from "react";
import { useMe } from "@/providers/app-providers";
import { visibleNav } from "./nav";

/** Cmd/Ctrl-K: jump to any module, or search accounts by email. */
export function CommandPalette() {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const router = useRouter();
  const me = useMe();

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setOpen((v) => !v);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  if (!me) return null;
  const go = (href: string) => {
    setOpen(false);
    setQuery("");
    router.push(href);
  };
  const canSearchUsers = me.permissions.includes("users.read");

  return (
    <>
      <button
        type="button"
        onClick={() => setOpen(true)}
        className="flex h-8 w-full max-w-72 items-center gap-2 rounded-[var(--radius-control)] border border-border bg-surface px-2.5 text-[13px] text-subtle hover:border-border-strong"
      >
        <Search className="size-4" aria-hidden />
        <span className="flex-1 text-left">ค้นหาหรือไปที่…</span>
        <kbd className="hidden rounded-[4px] border border-border px-1.5 text-[11px] text-muted sm:inline">⌘K</kbd>
      </button>
      <D.Root open={open} onOpenChange={setOpen}>
        <D.Portal>
          <D.Overlay className="fixed inset-0 z-50 bg-black/60" />
          <D.Content className="fixed top-[12vh] left-1/2 z-50 w-[calc(100vw-2rem)] max-w-xl -translate-x-1/2 overflow-hidden rounded-[var(--radius-panel)] border border-border bg-surface">
            <D.Title className="sr-only">ค้นหา</D.Title>
            <D.Description className="sr-only">ไปที่หน้าต่างๆ หรือค้นหาบัญชีผู้ใช้</D.Description>
            <Command label="ค้นหา" loop>
              <div className="flex items-center gap-2 border-b border-border px-3">
                <Search className="size-4 text-subtle" aria-hidden />
                <Command.Input value={query} onValueChange={setQuery} placeholder="พิมพ์ชื่อหน้า หรืออีเมลผู้ใช้" className="h-12 flex-1 bg-transparent text-sm outline-none placeholder:text-subtle" />
              </div>
              <Command.List className="max-h-[50vh] overflow-y-auto p-1.5">
                <Command.Empty className="px-3 py-6 text-center text-[13px] text-muted">ไม่พบหน้าที่ตรงกัน</Command.Empty>
                {canSearchUsers && query.trim().length >= 2 ? (
                  <Command.Group heading="ผู้ใช้" className="text-[12px] text-subtle [&_[cmdk-group-heading]]:px-2 [&_[cmdk-group-heading]]:py-1.5">
                    <Command.Item value={`search-users ${query}`} onSelect={() => go(`/users?q=${encodeURIComponent(query.trim())}`)} className="flex h-9 cursor-pointer items-center gap-2.5 rounded-[5px] px-2 text-sm text-fg data-[selected=true]:bg-surface-2">
                      ค้นหาผู้ใช้ “{query.trim()}”
                    </Command.Item>
                  </Command.Group>
                ) : null}
                {visibleNav(me).map((group) => (
                  <Command.Group key={group.label} heading={group.label} className="text-[12px] text-subtle [&_[cmdk-group-heading]]:px-2 [&_[cmdk-group-heading]]:py-1.5">
                    {group.items.map((item) => (
                      <Command.Item
                        key={item.href}
                        value={`${item.label} ${item.keywords ?? ""}`}
                        onSelect={() => go(item.href)}
                        className="flex h-9 cursor-pointer items-center gap-2.5 rounded-[5px] px-2 text-sm text-fg data-[selected=true]:bg-surface-2"
                      >
                        <item.icon className="size-4 text-muted" aria-hidden />
                        {item.label}
                      </Command.Item>
                    ))}
                  </Command.Group>
                ))}
              </Command.List>
            </Command>
          </D.Content>
        </D.Portal>
      </D.Root>
    </>
  );
}
