import { Check, CircleAlert, LoaderCircle } from "lucide-react";
import { t } from "../lib/i18n";
import { brand } from "./members";
import type { Step } from "./useBootTasks";

export type { BootResult } from "./useBootTasks";

/**
 * Branded launch screen with honest progress of the start-up work. Shown after the
 * intro only when that work has not finished yet.
 */
export function LaunchScreen({ steps }: { steps: Step[] }) {
  const complete = steps.filter((s) => s.state === "done" || s.state === "failed").length;
  return (
    <div className="launch" role="status" aria-live="polite" aria-label={t("Starting R9-CLOUD")}>
      <div className="launch-glow" aria-hidden="true" />
      <div className="launch-card">
        <div className="launch-logo">
          <img src={brand.logo} alt="R9-CLOUD" draggable={false} />
        </div>
        <p className="launch-sub">{t("Your sounds. Always within reach.")}</p>
        <div className="launch-bar" aria-hidden="true">
          <i style={{ width: `${(complete / steps.length) * 100}%` }} />
        </div>
        <ul className="launch-steps">
          {steps.map((step) => (
            <li key={step.id} data-state={step.state}>
              {step.state === "done" ? <Check size={14} /> : step.state === "failed" ? <CircleAlert size={14} /> : <LoaderCircle size={14} className={step.state === "running" ? "spin" : ""} />}
              <span>{t(step.label)}</span>
              {step.state === "failed" && <small>{t(step.id === "sync" ? "Offline — using saved library" : "Will retry in the app")}</small>}
            </li>
          ))}
        </ul>
      </div>
    </div>
  );
}
