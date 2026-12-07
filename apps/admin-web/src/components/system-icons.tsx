"use client";

import {
  Activity,
  AudioLines,
  BarChart3,
  Bell,
  Blocks,
  Boxes,
  Cog,
  CreditCard,
  DatabaseBackup,
  Download,
  FolderInput,
  HardDrive,
  ImageIcon,
  Images,
  LayoutDashboard,
  ListChecks,
  ListMusic,
  type LucideIcon,
  Package,
  Rocket,
  ScrollText,
  Server,
  Settings,
  Shield,
  ShieldCheck,
  Sparkles,
  TerminalSquare,
  Users,
  Waves,
} from "lucide-react";
import { useId } from "react";
import { cn } from "@/lib/utils";
import { type Brand, BrandIcon } from "./brand-icon";

/* ------------------------------------------------------------------ tiles */

/** Two-stop colours for glyph tiles, by what the page or service is about. */
const HUES = {
  violet: ["#7c74ff", "#4f46e5"],
  blue: ["#4aa3ff", "#2563eb"],
  teal: ["#2dd4bf", "#0d9488"],
  green: ["#4ade80", "#16a34a"],
  amber: ["#fbbf24", "#d97706"],
  orange: ["#fb923c", "#ea580c"],
  rose: ["#fb7185", "#e11d48"],
  slate: ["#94a3b8", "#475569"],
  sky: ["#38bdf8", "#0284c7"],
} as const;
export type Hue = keyof typeof HUES;

/** A glyph on a lit, slightly raised tile, like an app icon. Decorative unless titled. */
export function GlyphTile({ icon: Icon, hue = "violet", size = 36, className, title }: { icon: LucideIcon; hue?: Hue; size?: number; className?: string; title?: string }) {
  const [from, to] = HUES[hue];
  return (
    <span
      role={title ? "img" : undefined}
      aria-label={title}
      aria-hidden={title ? undefined : true}
      className={cn("relative grid shrink-0 place-items-center overflow-hidden text-white", className)}
      style={{
        width: size,
        height: size,
        borderRadius: Math.round(size * 0.28),
        background: `linear-gradient(145deg, ${from} 0%, ${to} 100%)`,
        boxShadow: `0 1px 0 rgb(255 255 255 / 0.35) inset, 0 -1px 0 rgb(0 0 0 / 0.18) inset, 0 4px 10px -4px ${to}`,
      }}
    >
      <span aria-hidden className="pointer-events-none absolute inset-x-0 top-0 h-1/2" style={{ background: "linear-gradient(180deg, rgb(255 255 255 / 0.28), transparent)" }} />
      <Icon className="relative" style={{ width: size * 0.52, height: size * 0.52 }} strokeWidth={2} />
    </span>
  );
}

/** A real product logo on a light tile (dark marks follow the text colour). */
export function LogoTile({ brand, size = 36, className, title }: { brand: Brand; size?: number; className?: string; title?: string }) {
  return (
    <span
      className={cn("grid shrink-0 place-items-center border border-border bg-surface", className)}
      style={{ width: size, height: size, borderRadius: Math.round(size * 0.28), boxShadow: "0 1px 2px rgb(0 0 0 / 0.06)" }}
    >
      <BrandIcon brand={brand} size={Math.round(size * 0.56)} title={title} />
    </span>
  );
}

/* --------------------------------------------------------------- per page */

const PAGES: { prefix: string; icon: LucideIcon; hue: Hue }[] = [
  { prefix: "/library", icon: AudioLines, hue: "violet" },
  { prefix: "/packs", icon: Package, hue: "orange" },
  { prefix: "/files", icon: Images, hue: "sky" },
  { prefix: "/sources", icon: FolderInput, hue: "teal" },
  { prefix: "/plugins", icon: Blocks, hue: "rose" },
  { prefix: "/jobs", icon: ListChecks, hue: "amber" },
  { prefix: "/server", icon: Server, hue: "slate" },
  { prefix: "/monitoring", icon: Activity, hue: "green" },
  { prefix: "/storage", icon: HardDrive, hue: "blue" },
  { prefix: "/backups", icon: DatabaseBackup, hue: "teal" },
  { prefix: "/releases", icon: Rocket, hue: "rose" },
  { prefix: "/analytics", icon: BarChart3, hue: "blue" },
  { prefix: "/audit", icon: ScrollText, hue: "slate" },
  { prefix: "/users", icon: Users, hue: "sky" },
  { prefix: "/security", icon: ShieldCheck, hue: "green" },
  { prefix: "/notifications", icon: Bell, hue: "amber" },
  { prefix: "/billing", icon: CreditCard, hue: "violet" },
  { prefix: "/settings", icon: Settings, hue: "slate" },
];

/** The tile that heads each Admin page. */
export function PageGlyph({ pathname, size = 40 }: { pathname: string; size?: number }) {
  const page = PAGES.find((p) => pathname === p.prefix || pathname.startsWith(`${p.prefix}/`));
  return <GlyphTile icon={page?.icon ?? LayoutDashboard} hue={page?.hue ?? "violet"} size={size} />;
}

/* --------------------------------------------------------- per service */

const R9_SERVICES: Record<string, { icon: LucideIcon; hue: Hue; label: string }> = {
  api: { icon: Server, hue: "violet", label: "Core API" },
  media: { icon: Waves, hue: "teal", label: "สตรีมเสียงและปก" },
  derive: { icon: Cog, hue: "amber", label: "สร้างไฟล์ preview" },
  import: { icon: Download, hue: "sky", label: "นำเข้าจาก Drive/ZIP" },
  covers: { icon: ImageIcon, hue: "orange", label: "หาปกแพ็กและ AI" },
  waveforms: { icon: Activity, hue: "green", label: "สร้าง waveform" },
  worker: { icon: Cog, hue: "slate", label: "วิเคราะห์เสียง" },
  "catalog-previews": { icon: ListMusic, hue: "blue", label: "preview ของคลัง" },
  agent: { icon: Shield, hue: "slate", label: "ตัวกลางควบคุม Docker" },
  "ai-relay": { icon: Sparkles, hue: "violet", label: "ทางเชื่อมไป 9router" },
  builder: { icon: Boxes, hue: "slate", label: "build" },
};

/** What a container or host service is, in words a team member would use. */
export function serviceLabel(name: string, image = ""): string {
  const n = name.toLowerCase();
  if (R9_SERVICES[n]) return R9_SERVICES[n].label;
  if (n.includes("postgres") || image.includes("postgres")) return "ฐานข้อมูล PostgreSQL";
  if (n === "tunnel" || image.includes("cloudflared")) return "Cloudflare Tunnel";
  if (n === "admin") return "Admin Web";
  if (n.includes("9router")) return "AI router";
  if (n.includes("umami")) return "สถิติเว็บ Umami";
  if (n.includes("mysql")) return "ฐานข้อมูลเว็บ WordPress";
  if (n.includes("redis")) return "แคช Redis";
  if (n.includes("fpm") || n.includes("php")) return "PHP สำหรับเว็บไซต์";
  if (n.includes("x-ui") || n.includes("xray")) return "VPN x-ui";
  if (n.includes("docker") || n.includes("containerd")) return "Docker Engine";
  if (n.includes("nginx")) return "เว็บเซิร์ฟเวอร์ Nginx";
  if (n.includes("ssh")) return "SSH";
  if (n.includes("db-relay")) return "ทางเชื่อมฐานข้อมูล";
  return "";
}

function brandFor(name: string, image: string): Brand | null {
  const n = `${name} ${image}`.toLowerCase();
  if (n.includes("postgres") || n.includes("db-relay")) return "postgresql";
  if (n.includes("cloudflared") || n === "tunnel ") return "cloudflare";
  if (n.includes("mysql")) return "mysql";
  if (n.includes("redis")) return "redis";
  if (n.includes("fpm") || n.includes("php")) return "php";
  if (n.includes("umami")) return "umami";
  if (n.includes("nginx")) return "nginx";
  if (n.includes("wordpress")) return "wordpress";
  if (n.includes("r9-cloud-admin") || name === "admin") return "nextdotjs";
  if (n.includes("docker") || n.includes("containerd")) return "docker";
  if (n.includes("ssh")) return "ubuntu";
  return null;
}

/** The icon for a container or host service: its real logo where it has one. */
export function ServiceIcon({ name, image = "", size = 36 }: { name: string; image?: string; size?: number }) {
  const n = name.toLowerCase();
  if (n === "tunnel") return <LogoTile brand="cloudflare" size={size} />;
  const own = R9_SERVICES[n];
  if (own) return <GlyphTile icon={own.icon} hue={own.hue} size={size} />;
  const brand = brandFor(n, image.toLowerCase());
  if (brand) return <LogoTile brand={brand} size={size} />;
  if (n.includes("x-ui") || n.includes("xray")) return <GlyphTile icon={Shield} hue="blue" size={size} />;
  if (n.includes("9router")) return <GlyphTile icon={Sparkles} hue="violet" size={size} />;
  return <GlyphTile icon={TerminalSquare} hue="slate" size={size} />;
}

/* ------------------------------------------------------- illustrations */

/** A desktop computer running the R9 CLOUD app. */
export function AppArt({ size = 56 }: { size?: number }) {
  const id = useId();
  return (
    <svg viewBox="0 0 64 64" width={size} height={size} aria-hidden>
      <defs>
        <linearGradient id={`${id}s`} x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stopColor="#7c74ff" />
          <stop offset="1" stopColor="#312e81" />
        </linearGradient>
        <linearGradient id={`${id}b`} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#e4e4e7" />
          <stop offset="1" stopColor="#a1a1aa" />
        </linearGradient>
      </defs>
      <rect x="6" y="9" width="52" height="34" rx="4" fill="#18181b" />
      <rect x="9" y="12" width="46" height="28" rx="2" fill={`url(#${id}s)`} />
      <path d="M14 30h3v-6h3v10h3V20h3v16h3v-9h3v5h3v-12h3v14h3v-6h3" fill="none" stroke="#fff" strokeOpacity=".9" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" />
      <path d="M26 43h12l2 8H24z" fill={`url(#${id}b)`} />
      <rect x="18" y="51" width="28" height="4" rx="2" fill={`url(#${id}b)`} />
      <path d="M9 12h46v6H9z" fill="#fff" opacity=".08" />
    </svg>
  );
}

/** A rack server with status lights. */
export function ServerArt({ size = 56, tone = "ok" }: { size?: number; tone?: "ok" | "warn" | "down" }) {
  const id = useId();
  const led = tone === "ok" ? "#22c55e" : tone === "warn" ? "#f59e0b" : "#ef4444";
  return (
    <svg viewBox="0 0 64 64" width={size} height={size} aria-hidden>
      <defs>
        <linearGradient id={`${id}u`} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#52525b" />
          <stop offset="1" stopColor="#27272a" />
        </linearGradient>
      </defs>
      {[8, 25, 42].map((y, i) => (
        <g key={y}>
          <rect x="8" y={y} width="48" height="14" rx="3" fill={`url(#${id}u)`} />
          <rect x="8" y={y} width="48" height="3" rx="1.5" fill="#fff" opacity=".1" />
          {[0, 1, 2, 3, 4].map((k) => (
            <rect key={k} x={14 + k * 4} y={y + 5} width="2" height="5" rx="1" fill="#18181b" />
          ))}
          <circle cx="46" cy={y + 7} r="2" fill={i === 0 ? led : "#22c55e"} />
          <circle cx="51" cy={y + 7} r="2" fill={i === 1 ? "#635bff" : "#3f3f46"} />
        </g>
      ))}
    </svg>
  );
}

/** A database cylinder. */
export function DatabaseArt({ size = 56 }: { size?: number }) {
  const id = useId();
  return (
    <svg viewBox="0 0 64 64" width={size} height={size} aria-hidden>
      <defs>
        <linearGradient id={`${id}d`} x1="0" y1="0" x2="1" y2="0">
          <stop offset="0" stopColor="#1e40af" />
          <stop offset=".5" stopColor="#3b82f6" />
          <stop offset="1" stopColor="#1e3a8a" />
        </linearGradient>
      </defs>
      <path d="M12 14v36c0 4 9 7 20 7s20-3 20-7V14z" fill={`url(#${id}d)`} />
      <path d="M12 26c0 4 9 7 20 7s20-3 20-7M12 38c0 4 9 7 20 7s20-3 20-7" fill="none" stroke="#bfdbfe" strokeOpacity=".55" strokeWidth="1.5" />
      <ellipse cx="32" cy="14" rx="20" ry="7" fill="#93c5fd" />
      <ellipse cx="32" cy="14" rx="14" ry="4" fill="#dbeafe" opacity=".5" />
    </svg>
  );
}

/** A globe with edge points, for the CDN. */
export function EdgeArt({ size = 56 }: { size?: number }) {
  const id = useId();
  return (
    <svg viewBox="0 0 64 64" width={size} height={size} aria-hidden>
      <defs>
        <radialGradient id={`${id}g`} cx=".35" cy=".3" r=".8">
          <stop offset="0" stopColor="#fed7aa" />
          <stop offset=".55" stopColor="#f97316" />
          <stop offset="1" stopColor="#9a3412" />
        </radialGradient>
      </defs>
      <circle cx="32" cy="32" r="22" fill={`url(#${id}g)`} />
      <g fill="none" stroke="#fff" strokeOpacity=".55" strokeWidth="1.3">
        <ellipse cx="32" cy="32" rx="9" ry="22" />
        <path d="M10 32h44M13 21h38M13 43h38" />
      </g>
      {(
        [
          [18, 18],
          [46, 24],
          [40, 46],
          [20, 42],
        ] as const
      ).map(([x, y]) => (
        <circle key={`${x}${y}`} cx={x} cy={y} r="2.6" fill="#fff" />
      ))}
    </svg>
  );
}

/** A small stack of containers, for the workers. */
export function ContainersArt({ size = 56 }: { size?: number }) {
  const boxes = [
    { x: 8, y: 34, light: "#60a5fa", dark: "#1d4ed8" },
    { x: 34, y: 34, light: "#34d399", dark: "#047857" },
    { x: 21, y: 12, light: "#fbbf24", dark: "#b45309" },
  ];
  return (
    <svg viewBox="0 0 64 64" width={size} height={size} aria-hidden>
      {boxes.map(({ x, y, light, dark }) => (
        <g key={`${x}${y}`}>
          <rect x={x} y={y} width="22" height="18" rx="2.5" fill={dark} />
          <rect x={x} y={y} width="22" height="4" rx="2" fill={light} />
          {[0, 1, 2, 3].map((k) => (
            <rect key={k} x={x + 3 + k * 4.5} y={y + 7} width="2" height="9" rx="1" fill="#000" opacity=".22" />
          ))}
        </g>
      ))}
    </svg>
  );
}
