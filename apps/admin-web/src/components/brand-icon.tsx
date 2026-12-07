import {
  siAnthropic,
  siApple,
  siBackblaze,
  siCloudflare,
  siDiscord,
  siDocker,
  siGithub,
  siGmail,
  siGoogle,
  siGoogledrive,
  siLinux,
  siMacos,
  siMysql,
  siNextdotjs,
  siNginx,
  siPhp,
  siPostgresql,
  siRedis,
  siUbuntu,
  siUmami,
  siWordpress,
  siStripe,
  type SimpleIcon,
} from "simple-icons";
import { cn } from "@/lib/utils";

/** Logos of the services R9 CLOUD talks to (Simple Icons, CC0). */
const BRANDS = {
  anthropic: siAnthropic,
  apple: siApple,
  backblaze: siBackblaze,
  cloudflare: siCloudflare,
  discord: siDiscord,
  docker: siDocker,
  github: siGithub,
  gmail: siGmail,
  google: siGoogle,
  googledrive: siGoogledrive,
  linux: siLinux,
  macos: siMacos,
  windows: { title: "Windows", hex: "0078D4", path: "M0 0h11.377v11.372H0zm12.623 0H24v11.372H12.623zM0 12.623h11.377V24H0zm12.623 0H24V24H12.623z" },
  postgresql: siPostgresql,
  stripe: siStripe,
  mysql: siMysql,
  nextdotjs: siNextdotjs,
  nginx: siNginx,
  php: siPhp,
  redis: siRedis,
  ubuntu: siUbuntu,
  umami: siUmami,
  wordpress: siWordpress,
} satisfies Record<string, Pick<SimpleIcon, "title" | "hex" | "path">>;

export type Brand = keyof typeof BRANDS;

/** Near-black marks follow the text colour so they stay visible in dark mode. */
function tooDark(hex: string) {
  const n = Number.parseInt(hex, 16);
  const [r, g, b] = [(n >> 16) & 255, (n >> 8) & 255, n & 255];
  return 0.2126 * r + 0.7152 * g + 0.0722 * b < 60;
}

export function BrandIcon({ brand, size = 16, mono = false, className, title }: { brand: Brand; size?: number; mono?: boolean; className?: string; title?: string }) {
  const icon = BRANDS[brand];
  const fill = mono || tooDark(icon.hex) ? "currentColor" : `#${icon.hex}`;
  return (
    <svg
      role={title ? "img" : undefined}
      aria-hidden={title ? undefined : true}
      aria-label={title}
      viewBox="0 0 24 24"
      width={size}
      height={size}
      className={cn("shrink-0", className)}
      fill={fill}
    >
      {title ? <title>{title}</title> : null}
      <path d={icon.path} />
    </svg>
  );
}

/** Logo for a release platform. */
export function osBrand(os: string): Brand | null {
  const n = os.toLowerCase();
  if (n.includes("mac") || n.includes("darwin")) return "macos";
  if (n.includes("win")) return "windows";
  if (n.includes("linux")) return "linux";
  return null;
}

/** Which logo stands for a monitored service or check, if any. */
export function serviceBrand(name: string): Brand | null {
  const n = name.toLowerCase();
  if (n.includes("database") || n.includes("postgres")) return "postgresql";
  if (n.includes("tunnel") || n.includes("cdn") || n.includes("r2") || n === "media" || n.includes("storage")) return "cloudflare";
  if (n.includes("google drive") || n === "drive" || n.includes("gdrive")) return "googledrive";
  if (n.includes("discord")) return "discord";
  if (["api", "import", "derive", "worker", "covers", "waveforms", "catalog-previews", "ai-relay"].includes(n)) return "docker";
  return null;
}
