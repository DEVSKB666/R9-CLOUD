import {
  Activity,
  AudioLines,
  Bell,
  BarChart3,
  Blocks,
  CreditCard,
  DatabaseBackup,
  Download,
  FolderInput,
  FolderOpen,
  HardDrive,
  Images,
  LayoutDashboard,
  ListChecks,
  Package,
  Rocket,
  ScrollText,
  Server,
  Settings,
  ShieldCheck,
  Users,
  type LucideIcon,
} from "lucide-react";
import { can, type Me, type Perm } from "@/lib/perms";

export interface NavItem {
  href: string;
  label: string;
  icon: LucideIcon;
  perm: Perm;
  /** Extra condition beyond the permission (billing enabled, …). */
  when?: (me: Me) => boolean;
  keywords?: string;
}

export interface NavGroup {
  label: string;
  items: NavItem[];
}

export const NAV: NavGroup[] = [
  { label: "ภาพรวม", items: [{ href: "/", label: "Overview", icon: LayoutDashboard, perm: "admin.read", keywords: "dashboard ภาพรวม" }] },
  {
    label: "เนื้อหา",
    items: [
      { href: "/library", label: "Audio Library", icon: AudioLines, perm: "admin.read", keywords: "samples เสียง metadata duplicate" },
      { href: "/packs", label: "Sample Packs", icon: Package, perm: "admin.read", keywords: "pack cover artist แพ็ก" },
      { href: "/projects", label: "Project Library", icon: FolderOpen, perm: "admin.read", keywords: "fl studio flp project โปรเจกต์ zip เพลง" },
      { href: "/files", label: "คลังไฟล์", icon: Images, perm: "admin.read", keywords: "uploads files covers รูปปก" },
      { href: "/sources", label: "Sources & Imports", icon: FolderInput, perm: "admin.read", keywords: "drive import zip นำเข้า" },
      { href: "/plugins", label: "Plugins", icon: Blocks, perm: "admin.read", when: (me) => me.features?.plugins !== false, keywords: "vst au clap" },
    ],
  },
  {
    label: "ระบบ",
    items: [
      { href: "/jobs", label: "Jobs", icon: ListChecks, perm: "admin.read", keywords: "queue งาน retry" },
      { href: "/server", label: "Server", icon: Server, perm: "admin.read", keywords: "docker container cdn network ram cpu restart เซิร์ฟเวอร์" },
      { href: "/monitoring", label: "Monitoring", icon: Activity, perm: "admin.read", keywords: "health cpu memory service" },
      { href: "/storage", label: "Storage & CDN", icon: HardDrive, perm: "admin.read", keywords: "r2 bucket quota" },
      { href: "/backups", label: "Backup & Recovery", icon: DatabaseBackup, perm: "admin.read", when: (me) => me.features?.backups !== false, keywords: "restore สำรอง" },
      { href: "/releases", label: "Desktop Releases", icon: Rocket, perm: "admin.read", when: (me) => me.features?.releases !== false, keywords: "update version" },
    ],
  },
  {
    label: "ข้อมูลเชิงลึก",
    items: [
      { href: "/analytics", label: "Analytics", icon: BarChart3, perm: "analytics.read", when: (me) => me.features?.analytics !== false, keywords: "dau mau streams downloads" },
      { href: "/audit", label: "Audit Logs", icon: ScrollText, perm: "audit.read", keywords: "log ประวัติ" },
    ],
  },
  {
    label: "การจัดการ",
    items: [
      { href: "/users", label: "Users", icon: Users, perm: "users.read", keywords: "account ผู้ใช้ suspend" },
      { href: "/security", label: "Security Center", icon: ShieldCheck, perm: "admin.read", keywords: "mfa session role staff" },
      { href: "/notifications", label: "Notifications", icon: Bell, perm: "admin.read", keywords: "alert แจ้งเตือน" },
      { href: "/billing", label: "Billing", icon: CreditCard, perm: "billing.manage", when: (me) => me.billingEnabled, keywords: "plans orders credits" },
      { href: "/downloads", label: "ดาวน์โหลดเพลง", icon: Download, perm: "settings.write", keywords: "download music deezer tidal qobuz credentials เพลง" },
      { href: "/download-logs", label: "ประวัติดาวน์โหลด", icon: Activity, perm: "admin.read", keywords: "download history logs ประวัติ โหลด" },
      { href: "/settings", label: "Settings", icon: Settings, perm: "admin.read", keywords: "flags maintenance ตั้งค่า" },
    ],
  },
];

export function visibleNav(me: Me): NavGroup[] {
  return NAV.map((group) => ({ ...group, items: group.items.filter((item) => can(me, item.perm) && (!item.when || item.when(me))) })).filter((g) => g.items.length > 0);
}

export function titleFor(pathname: string): string {
  const all = NAV.flatMap((g) => g.items);
  const match = all.filter((i) => (i.href === "/" ? pathname === "/" : pathname === i.href || pathname.startsWith(`${i.href}/`))).sort((a, b) => b.href.length - a.href.length)[0];
  return match?.label ?? "R9-CLOUD Admin";
}
