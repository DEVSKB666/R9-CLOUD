"use client";

import { useEffect } from "react";
import { useMe } from "@/providers/app-providers";

const DEFAULT_ACCENT = "#635bff";

/** Text on the accent: white unless the colour is light. */
function foreground(hex: string) {
  const n = Number.parseInt(hex.slice(1), 16);
  const [r, g, b] = [(n >> 16) & 255, (n >> 8) & 255, n & 255];
  return 0.2126 * r + 0.7152 * g + 0.0722 * b > 165 ? "#18181b" : "#ffffff";
}

/** Applies the Branding setting (accent colour, product name) to the whole console. */
export function BrandTheme() {
  const branding = useMe()?.branding;
  const accent = branding?.accent?.trim() ?? "";
  const name = branding?.productName?.trim() ?? "";

  useEffect(() => {
    const root = document.documentElement.style;
    const props = ["--primary", "--primary-fg", "--primary-soft", "--ring"];
    if (!/^#[0-9a-f]{6}$/i.test(accent) || accent.toLowerCase() === DEFAULT_ACCENT) {
      for (const p of props) root.removeProperty(p);
      return;
    }
    root.setProperty("--primary", accent);
    root.setProperty("--primary-fg", foreground(accent));
    root.setProperty("--primary-soft", `color-mix(in srgb, ${accent} 14%, transparent)`);
    root.setProperty("--ring", accent);
    return () => {
      for (const p of props) root.removeProperty(p);
    };
  }, [accent]);

  useEffect(() => {
    if (!name) return;
    const base = `${name} Admin`;
    if (!document.title.includes(name)) document.title = base;
  }, [name]);

  return null;
}
