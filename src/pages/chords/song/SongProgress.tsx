import { useEffect, useRef } from "react";
import { t } from "../../../lib/i18n";
import { useEffects } from "../../../motion/EffectsProvider";
import { creep, songJobCeiling, songJobFraction, type SongJob } from "./useSongChords";

const STEPS: { stages: SongJob["stage"][]; label: string }[] = [
  { stages: ["decoding", "loading"], label: "Opening the song" },
  { stages: ["chords"], label: "Listening for chords" },
  { stages: ["beats"], label: "Finding the beat" },
  { stages: ["separating"], label: "Separating the instruments" },
  { stages: ["notes"], label: "Writing down the notes" },
];

/** The listening meter: it moves every frame (smooth between the AI's
 *  progress reports), with the three steps under it. */
export function SongProgress({ job, onCancel }: { job: SongJob; onCancel: () => void }) {
  const { level } = useEffects();
  const fill = useRef<HTMLSpanElement>(null);
  const number = useRef<HTMLSpanElement>(null);
  const shown = useRef(0);
  const target = useRef({ done: 0, ceiling: 0 });
  target.current = { done: songJobFraction(job), ceiling: songJobCeiling(job) };

  useEffect(() => {
    let frame = 0;
    let last = performance.now();
    const draw = () => {
      if (fill.current) fill.current.style.transform = `scaleX(${shown.current})`;
      if (number.current) number.current.textContent = `${Math.floor(shown.current * 100)}%`;
    };
    const tick = (now: number) => {
      const seconds = Math.min(0.1, (now - last) / 1000);
      last = now;
      shown.current = creep(shown.current, target.current.done, target.current.ceiling, seconds);
      draw();
      frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(frame);
  }, []);

  const step = STEPS.findIndex((s) => s.stages.includes(job.stage));
  return (
    <div className={`song-listening ${level === "off" ? "is-still" : ""}`} aria-live="polite">
      <div className="song-listening-head">
        <strong>{job.title ?? t("Your song")}</strong>
        <span ref={number} className="song-listening-number">
          0%
        </span>
      </div>
      <div className="song-progress" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(songJobFraction(job) * 100)} aria-label={t("Listening for chords")}>
        <span ref={fill} className="song-progress-fill">
          <span className="song-progress-sheen" />
        </span>
      </div>
      <ol className="song-steps">
        {STEPS.map((s, i) => (
          <li key={s.label} className={i < step ? "is-done" : i === step ? "is-active" : ""}>
            <span className="song-step-dot" aria-hidden="true" />
            {t(s.label)}
          </li>
        ))}
      </ol>
      <button className="chords-text-button" onClick={onCancel}>
        {t("Cancel")}
      </button>
    </div>
  );
}
