import { Download, LoaderCircle, RefreshCw, RotateCw } from "lucide-react";
import { t } from "../../lib/i18n";
import { checkForUpdates, installUpdate, restartIntoUpdate, type UpdateState } from "../../lib/updates";

/** Release notes as plain text: headings, bullets and paragraphs only, never HTML. */
export function ReleaseNotes({ text }: { text: string }) {
  const lines = text.split(/\r?\n/).map((l) => l.trim()).filter(Boolean).slice(0, 40);
  if (!lines.length) return null;
  return (
    <div className="release-notes">
      {lines.map((line, i) =>
        /^#{1,6}\s/.test(line) ? (
          <h4 key={i}>{line.replace(/^#{1,6}\s+/, "")}</h4>
        ) : /^[-*]\s/.test(line) ? (
          <p key={i} className="release-note-item">{line.replace(/^[-*]\s+/, "").replace(/\*\*/g, "")}</p>
        ) : (
          <p key={i}>{line.replace(/\*\*/g, "")}</p>
        ),
      )}
    </div>
  );
}

function megabytes(bytes: number) {
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}

/** The progress bar and the one button that moves the update forward. */
export function UpdateAction({ u }: { u: UpdateState }) {
  if (u.status === "downloading") {
    const percent = u.progress.total ? Math.min(100, Math.round((u.progress.downloaded / u.progress.total) * 100)) : null;
    return (
      <div className="update-progress" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent ?? undefined} aria-label={t("Downloading update")}>
        <div className="update-progress-track">
          <div className={`update-progress-fill${percent === null ? " indeterminate" : ""}`} style={percent === null ? undefined : { width: `${percent}%` }} />
        </div>
        <span>
          {t("Downloading…")} {percent !== null ? `${percent}%` : megabytes(u.progress.downloaded)}
        </span>
      </div>
    );
  }
  if (u.status === "ready")
    return (
      <button type="button" className="button primary" onClick={restartIntoUpdate}>
        <RotateCw size={15} /> {t("Restart to finish")}
      </button>
    );
  if (u.status === "available")
    return (
      <button type="button" className="button primary" onClick={() => void installUpdate()}>
        <Download size={15} /> {t("Install update")} {u.available?.version}
      </button>
    );
  return (
    <button type="button" className="button secondary" disabled={u.status === "checking"} onClick={() => void checkForUpdates()}>
      {u.status === "checking" ? <LoaderCircle size={15} className="spin" /> : <RefreshCw size={15} />} {t("Check for updates")}
    </button>
  );
}

/** One line describing where the update stands. */
export function updateSummary(u: UpdateState) {
  switch (u.status) {
    case "checking":
      return t("Checking for updates…");
    case "upToDate":
      return t("R9 CLOUD is up to date.");
    case "available":
      return `${t("Version")} ${u.available?.version} ${t("is ready to install.")}`;
    case "downloading":
      return t("Downloading the update. You can keep working.");
    case "ready":
      return t("The update is installed. Restart R9 CLOUD to finish.");
    case "error":
      return `${t("Could not update")}: ${u.error}`;
    default:
      return t("R9 CLOUD checks for updates on its own.");
  }
}
