import { useEffect, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { t } from "../../lib/i18n";
import { detectPlatform } from "./nativeFeel";

/**
 * Minimize, maximize and close for Windows, where the window has no system
 * title bar so the app's own header can be the title bar. macOS keeps its
 * native traffic lights.
 */
export function WindowControls() {
  const [maximized, setMaximized] = useState(false);
  const show = isTauri() && detectPlatform() === "windows";
  useEffect(() => {
    if (!show) return;
    let stop: (() => void) | undefined;
    let alive = true;
    void import("@tauri-apps/api/window").then(async ({ getCurrentWindow }) => {
      const win = getCurrentWindow();
      const read = () => void win.isMaximized().then((m) => alive && setMaximized(m)).catch(() => {});
      read();
      const off = await win.onResized(read);
      if (alive) stop = off;
      else off();
    });
    return () => {
      alive = false;
      stop?.();
    };
  }, [show]);
  if (!show) return null;
  const act = (what: "minimize" | "toggleMaximize" | "close") =>
    void import("@tauri-apps/api/window").then(({ getCurrentWindow }) => getCurrentWindow()[what]()).catch(() => {});
  return (
    <div className="win-controls">
      <button type="button" aria-label={t("Minimize")} onClick={() => act("minimize")}>
        <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
          <path d="M0 5h10" stroke="currentColor" strokeWidth="1" />
        </svg>
      </button>
      <button type="button" aria-label={t(maximized ? "Restore" : "Maximize")} onClick={() => act("toggleMaximize")}>
        {maximized ? (
          <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
            <path d="M2.5 0.5h7v7M0.5 2.5h7v7h-7z" fill="none" stroke="currentColor" strokeWidth="1" />
          </svg>
        ) : (
          <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
            <rect x="0.5" y="0.5" width="9" height="9" fill="none" stroke="currentColor" strokeWidth="1" />
          </svg>
        )}
      </button>
      <button type="button" className="close" aria-label={t("Close")} onClick={() => act("close")}>
        <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
          <path d="M0 0l10 10M10 0L0 10" stroke="currentColor" strokeWidth="1" />
        </svg>
      </button>
    </div>
  );
}
