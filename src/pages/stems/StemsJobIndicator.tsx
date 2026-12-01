import { useState } from "react";
import { Check, CircleAlert, Layers, Square } from "lucide-react";
import { t } from "../../lib/i18n";
import { GlassPopover } from "../../components/ui/Primitives";
import { cancelStems, dismissJob, isRunning, useStemsJob } from "./stemsJob";
import { jobFraction } from "./useStems";
import "./stems-job.css";

export const STAGE_LABELS: Record<string, string> = {
  decoding: "Reading the song",
  loading: "Starting the engine",
  separating: "Separating",
  refining: "Cleaning up drums",
  writing: "Saving stems",
  done: "Stems ready",
  error: "Separation failed",
  cancelled: "Separation cancelled",
};

/** Progress ring drawn as one SVG arc. */
function Ring({ value }: { value: number }) {
  const r = 8;
  const c = 2 * Math.PI * r;
  return (
    <svg className="stems-ring" viewBox="0 0 20 20" width={20} height={20} aria-hidden="true">
      <circle cx="10" cy="10" r={r} className="stems-ring-track" />
      <circle
        cx="10"
        cy="10"
        r={r}
        className="stems-ring-value"
        strokeDasharray={c}
        strokeDashoffset={c * (1 - value)}
        transform="rotate(-90 10 10)"
      />
    </svg>
  );
}

/** Top-bar pill for the stem separation job, visible on every page. */
export function StemsJobIndicator({ onOpen }: { onOpen: () => void }) {
  const { job, song, unseen } = useStemsJob();
  const [open, setOpen] = useState(false);
  if (!job) return null;
  const running = isRunning(job);
  if (!running && job.stage === "done" && !unseen) return null;
  const fraction = jobFraction(job);
  const percent = Math.round(fraction * 100);
  const tone = running ? "is-running" : job.stage === "done" ? "is-done" : "is-failed";
  const label = t(STAGE_LABELS[job.stage] ?? "Separating");
  const goToStems = () => {
    setOpen(false);
    onOpen();
    // A finished split stays "unseen" until the Stems page opens it in the mixer.
    if (job.stage === "error" || job.stage === "cancelled") dismissJob();
  };

  return (
    <GlassPopover
      label="Stem separation"
      open={open}
      onOpenChange={setOpen}
      className="stems-job-popover"
      trigger={
        <button
          className={`stems-job ${tone}`}
          aria-label={running ? `${label} ${percent}%` : label}
          title={song}
        >
          {running ? (
            <Ring value={fraction} />
          ) : job.stage === "done" ? (
            <Check size={16} />
          ) : (
            <CircleAlert size={16} />
          )}
          <span className="stems-job-text">{running ? `${percent}%` : label}</span>
          {running && (
            <span className="stems-job-bar" aria-hidden="true">
              <i style={{ transform: `scaleX(${fraction})` }} />
            </span>
          )}
        </button>
      }
    >
      <div className="stems-job-body">
        <div className="stems-job-song">
          <Layers size={16} />
          <strong title={song}>{song || t("Song")}</strong>
        </div>
        <p className="stems-job-stage">
          {label}
          {running && job.total && (job.stage === "separating" || job.stage === "refining") ? (
            <small>
              {t("Section")} {job.done ?? 0} / {job.total}
            </small>
          ) : null}
        </p>
        {running && (
          <div
            className="stems-job-meter"
            role="progressbar"
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={percent}
          >
            <i style={{ transform: `scaleX(${fraction})` }} />
          </div>
        )}
        {job.stage === "error" && job.error && <p className="stems-job-error">{job.error}</p>}
        <div className="stems-job-actions">
          {running && (
            <button className="button secondary" onClick={() => cancelStems()}>
              <Square size={13} />
              {t("Cancel")}
            </button>
          )}
          <button className="button primary" onClick={goToStems}>
            {job.stage === "done" ? t("Open stems") : t("Go to Stems")}
          </button>
        </div>
      </div>
    </GlassPopover>
  );
}
