import { useEffect, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { Download, LoaderCircle, X } from "lucide-react";
import { t } from "../../lib/i18n";

type Pending = { version: string; install: () => Promise<void> };

/** Checks GitHub Releases for a signed update once per launch (release builds only). */
export function UpdateBanner() {
  const [pending, setPending] = useState<Pending | null>(null);
  const [state, setState] = useState<"idle" | "installing" | "error">("idle");
  const [dismissed, setDismissed] = useState(false);

  useEffect(() => {
    if (!isTauri() || import.meta.env.DEV) return;
    let active = true;
    const timer = setTimeout(async () => {
      try {
        const { check } = await import("@tauri-apps/plugin-updater");
        const update = await check({ timeout: 15000 });
        if (!active || !update) return;
        setPending({
          version: update.version,
          install: async () => {
            await update.downloadAndInstall();
            const { relaunch } = await import("@tauri-apps/plugin-process");
            await relaunch();
          },
        });
      } catch {
        // Offline or GitHub unreachable: try again next launch.
      }
    }, 4000);
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, []);

  if (!pending || dismissed) return null;
  return (
    <div className="update-banner" role="status">
      <Download size={16} />
      <span>
        {state === "error"
          ? t("Update failed. Try again later.")
          : `${t("New version available")} ${pending.version}`}
      </span>
      <button
        type="button"
        className="button primary"
        disabled={state === "installing"}
        onClick={() => {
          setState("installing");
          pending.install().catch(() => setState("error"));
        }}
      >
        {state === "installing" ? <LoaderCircle size={14} className="spin" /> : null}
        {t(state === "installing" ? "Updating…" : "Update and restart")}
      </button>
      <button type="button" className="icon-button" aria-label={t("Dismiss")} onClick={() => setDismissed(true)}>
        <X size={14} />
      </button>
    </div>
  );
}
