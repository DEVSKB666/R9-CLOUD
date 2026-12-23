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

type Keys = Pick<KeyboardEvent, "key" | "ctrlKey" | "metaKey" | "shiftKey" | "altKey"> & { code?: string };

/** The letter pressed, whatever the layout or modifier did to `key` (Option+I on a Mac gives "ˆ"). */
function letter(e: Keys) {
  if (e.code?.startsWith("Key")) return e.code.slice(3).toLowerCase();
  return e.key.toLowerCase();
}

/**
 * Browser shortcuts that make no sense in the app: reload, print, find, save,
 * view source, the inspector, caret browsing, back/forward.
 */
export function isBrowserShortcut(e: Keys) {
  const mod = e.ctrlKey || e.metaKey;
  const key = e.key.toLowerCase();
  const l = letter(e);
  if (key === "f5" || key === "f7" || key === "f3" || key === "f12") return true;
  if (mod && ["r", "p", "s", "u", "f", "g", "j"].includes(l)) return true;
  // Inspector and console: Ctrl+Shift+I/J/C, and Cmd+Option+I/J/C on a Mac.
  if (mod && (e.shiftKey || e.altKey) && ["i", "j", "c"].includes(l)) return true;
  // History: Cmd+[ / Cmd+], Alt+Left/Right, Cmd+Left/Right are only "back" outside text.
  if (e.metaKey && (key === "[" || key === "]")) return true;
  if (e.altKey && !mod && (key === "arrowleft" || key === "arrowright")) return true;
  return false;
}

/** Shortcuts that act on text: harmless in a text field, but on the app they select or search the whole page. */
function textShortcut(e: Keys) {
  const mod = e.ctrlKey || e.metaKey;
  const l = letter(e);
  return mod && !e.shiftKey && !e.altKey && ["a", "f", "g"].includes(l);
}

/**
 * Release builds: no browser context menu ("Back", "Reload", "Inspect"), no
 * browser shortcuts, no page-wide text selection and no dragging images or
 * links out as files. Menus the app draws itself still open (they handle the
 * event first), text fields keep copy and paste, and dragging sounds into a
 * DAW is unaffected (it is a native drag started by the app, not an HTML one).
 */
export function installNativeFeel(doc: Document = document, production = !import.meta.env.DEV) {
  doc.documentElement.dataset.platform = detectPlatform();
  if (!production) return () => {};
  // No browser context menu anywhere — not even in text fields, where Windows
  // WebView2 showed "Inspect", "Import passwords" and "Emoji". Cut/copy/paste
  // stay on the keyboard. A menu the app draws itself stops the event first, so
  // it still opens.
  const onContext = (e: MouseEvent) => {
    e.preventDefault();
  };
  const onKey = (e: KeyboardEvent) => {
    const inText = editable(e.target);
    if (textShortcut(e)) {
      if (!inText) e.preventDefault();
      return;
    }
    if (isBrowserShortcut(e) && !(inText && e.altKey && !e.ctrlKey && !e.metaKey)) e.preventDefault();
  };
  const onDragStart = (e: DragEvent) => {
    if (!editable(e.target)) e.preventDefault();
  };
  doc.documentElement.dataset.production = "true";
  doc.addEventListener("contextmenu", onContext);
  doc.addEventListener("keydown", onKey);
  doc.addEventListener("dragstart", onDragStart);
  return () => {
    delete doc.documentElement.dataset.production;
    doc.removeEventListener("contextmenu", onContext);
    doc.removeEventListener("keydown", onKey);
    doc.removeEventListener("dragstart", onDragStart);
  };
}
