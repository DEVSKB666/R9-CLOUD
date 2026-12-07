/** The desktop app should feel like an app, not a web page in a window. */

export type Platform = "mac" | "windows" | "other";

export function detectPlatform(ua = navigator.userAgent): Platform {
  if (/Windows/i.test(ua)) return "windows";
  if (/Mac OS X|Macintosh/i.test(ua)) return "mac";
  return "other";
}

/** Text fields keep their own menu (cut, copy, paste) and shortcuts. */
function editable(target: EventTarget | null) {
  const el = target as HTMLElement | null;
  return !!el?.closest?.("input, textarea, select, [contenteditable=''], [contenteditable='true']");
}

/** Browser shortcuts that make no sense in the app: reload, print, find, save, view source, caret browsing. */
export function isBrowserShortcut(e: Pick<KeyboardEvent, "key" | "ctrlKey" | "metaKey" | "shiftKey" | "altKey">) {
  const mod = e.ctrlKey || e.metaKey;
  const key = e.key.toLowerCase();
  if (key === "f5" || key === "f7" || key === "f3") return true;
  if (key === "f12") return true;
  if (mod && ["r", "p", "s", "u", "f", "g", "j"].includes(key)) return true;
  if (mod && e.shiftKey && ["i", "j", "c"].includes(key)) return true;
  return false;
}

/**
 * Release builds: no browser context menu ("Back", "Reload", "Inspect") and no
 * browser shortcuts. Menus the app draws itself still open (they handle the
 * event first), and text fields keep copy and paste.
 */
export function installNativeFeel(doc: Document = document, production = !import.meta.env.DEV) {
  doc.documentElement.dataset.platform = detectPlatform();
  if (!production) return () => {};
  const onContext = (e: MouseEvent) => {
    if (!editable(e.target)) e.preventDefault();
  };
  const onKey = (e: KeyboardEvent) => {
    if (isBrowserShortcut(e) && !(editable(e.target) && (e.key.toLowerCase() === "f" || e.key.toLowerCase() === "g"))) e.preventDefault();
  };
  doc.addEventListener("contextmenu", onContext);
  doc.addEventListener("keydown", onKey);
  return () => {
    doc.removeEventListener("contextmenu", onContext);
    doc.removeEventListener("keydown", onKey);
  };
}
