import { t } from "../../lib/i18n";

/** Shown while a new library is being read, so a short list is not taken for all there is. */
export function SyncBar({ progress }: { progress: { done: number; total: number | null } | null }) {
  if (!progress) return null;
  const total = progress.total ? Math.max(progress.total, progress.done) : 0;
  const percent = total ? Math.floor((progress.done / total) * 100) : undefined;
  return (
    <div className="sync-bar">
      <span>
        <strong>{t("Loading library")}</strong> {progress.done.toLocaleString()}
        {total > 0 && ` / ${total.toLocaleString()}`} {t("sounds")}
      </span>
      <small>{t("You can listen while the rest arrives")}</small>
      <div className="sync-bar-track" role="progressbar" aria-label={t("Loading library")} aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent}>
        <i style={{ transform: `scaleX(${(percent ?? 0) / 100})` }} />
      </div>
    </div>
  );
}
