import { CircleAlert } from "lucide-react";
import { t } from "../lib/i18n";
import { brand } from "./members";
import type { Step } from "./useBootTasks";
import "./launch.css";

export type { BootResult } from "./useBootTasks";

export const COPYRIGHT = "© 2026 R9CLUB RADIO";

/**
 * The preload screen after the intro: the logo, one thin line that moves with
 * the real start-up work, and the step running now. Shown only while that work
 * is still going.
 */
export function LaunchScreen({ steps }: { steps: Step[] }) {
  const complete = steps.filter((s) => s.state === "done" || s.state === "failed").length;
  const running = steps.find((s) => s.state === "running") ?? steps.find((s) => s.state === "pending");
  const failed = steps.filter((s) => s.state === "failed");
  const percent = Math.round((complete / Math.max(1, steps.length)) * 100);
  return (
    <div className="launch preload" role="status" aria-live="polite" aria-label={t("Starting R9 CLOUD")}>
      <div className="preload-center">
        <div className="preload-logo">
          <img src={brand.logo} alt="R9 CLOUD" draggable={false} />
        </div>
        <p className="preload-tag">{t("Your sounds. Always within reach.")}</p>
        <div className="preload-line" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent} aria-label={t("Starting R9 CLOUD")}>
          <i style={{ width: `${percent}%` }} />
        </div>
        <p className="preload-step" key={running?.id ?? "done"}>
          {running ? t(running.label) : t("Opening your library")}
          <span>
            {complete}/{steps.length}
          </span>
        </p>
        {failed.length > 0 && (
          <ul className="preload-issues">
            {failed.map((s) => (
              <li key={s.id}>
                <CircleAlert size={13} aria-hidden />
                {t(s.label)}: {t(s.id === "sync" ? "Offline — using saved library" : "Will retry in the app")}
              </li>
            ))}
          </ul>
        )}
      </div>
      <footer className="preload-foot">
        <span>{COPYRIGHT}</span>
        <span>
          {t("Version")} {__APP_VERSION__}
        </span>
      </footer>
    </div>
  );
}
