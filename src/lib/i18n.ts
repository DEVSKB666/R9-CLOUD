import type { Settings } from "./types";
import th from "../locales/th.json";
let language: "th" | "en" = "th";
let active: Settings | null = null;
const systemTheme = matchMedia("(prefers-color-scheme: light)");
systemTheme.addEventListener("change", () => {
  if (active?.theme === "system") applyPreferences(active);
});
for (const query of [
  "(prefers-reduced-motion: reduce)",
  "(prefers-reduced-transparency: reduce)",
]) {
  matchMedia(query).addEventListener("change", () => {
    if (active) applyPreferences(active);
  });
}
const dictionary: Record<string, string> = th;
/** The language the app shows. */
export function currentLanguage(): "th" | "en" {
  return language;
}
export function t(value: string): string {
  if (language === "en" || !value) return value;
  const trimmed = value.trim();
  const translated = dictionary[trimmed];
  if (translated) return value.replace(trimmed, translated);
  return value;
}
export function applyPreferences(settings: Settings) {
  active = settings;
  language = settings.language === "en" ? "en" : "th";
  document.documentElement.lang = language;
  document.documentElement.dataset.theme =
    settings.theme === "system"
      ? matchMedia("(prefers-color-scheme: light)").matches
        ? "light"
        : "dark"
      : settings.theme;
  document.documentElement.dataset.density = settings.density;
  document.documentElement.dataset.reduceMotion = String(
    settings.reduceMotion ||
      matchMedia("(prefers-reduced-motion: reduce)").matches,
  );
  document.documentElement.dataset.reduceTransparency = String(
    settings.reduceTransparency ||
      matchMedia("(prefers-reduced-transparency: reduce)").matches,
  );
  document.documentElement.dataset.lgTheme =
    document.documentElement.dataset.theme;
  document.documentElement.style.setProperty(
    "--font-scale",
    String(settings.textScale / 100),
  );
  window.dispatchEvent(
    new CustomEvent("samplevault-preferences", { detail: settings }),
  );
}
