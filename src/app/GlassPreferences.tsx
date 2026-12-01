import { useEffect } from "react";
import { usePreferences } from "../components/glassyui/glass-provider";
import type { Settings } from "../lib/types";
export function GlassPreferences() {
  const { setPreferences } = usePreferences();
  useEffect(() => {
    const changed = (event: Event) => {
      const s = (event as CustomEvent<Settings>).detail;
      setPreferences({
        theme:
          document.documentElement.dataset.theme === "light" ? "light" : "dark",
        quality: "low",
        reduceMotion:
          s.reduceMotion ||
          matchMedia("(prefers-reduced-motion: reduce)").matches,
        reduceTransparency:
          s.reduceTransparency ||
          matchMedia("(prefers-reduced-transparency: reduce)").matches,
      });
    };
    window.addEventListener("samplevault-preferences", changed);
    return () => window.removeEventListener("samplevault-preferences", changed);
  }, [setPreferences]);
  return null;
}
