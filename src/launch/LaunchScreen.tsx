import { CircleAlert } from "lucide-react";
import { t } from "../lib/i18n";
import { PackArt } from "../components/ui/Waveform";
import { brand } from "./members";
import type { News, Step, SyncView } from "./useBootTasks";
import "./launch.css";

export type { BootResult } from "./useBootTasks";

export const COPYRIGHT = "© 2026 R9CLUB RADIO";

const IDLE: SyncView = { active: false, percent: 0, added: 0, known: false };

/**
 * The preload screen after the intro: the logo, one thin line that moves with
 * the real start-up work, and the step running now. While the cloud catalog
 * updates, the line follows the sync itself, so the app opens with the newest
 * sounds; after a few seconds the user may open now instead.
 */
export function LaunchScreen({
  steps,
  sync = IDLE,
  canSkip = false,
  onSkip,
}: {
  steps: Step[];
  sync?: SyncView;
  canSkip?: boolean;
  onSkip?: () => void;
}) {
  const complete = steps.filter((s) => s.state === "done" || s.state === "failed").length;
  const running = steps.find((s) => s.state === "running") ?? steps.find((s) => s.state === "pending");
  const failed = steps.filter((s) => s.state === "failed");
  const syncing = sync.active && sync.known && running?.id === "sync";
  const percent = syncing ? sync.percent : Math.round((complete / Math.max(1, steps.length)) * 100);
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
        <p className="preload-step" key={syncing ? "sync" : (running?.id ?? "done")}>
          {syncing ? t("Getting the newest sounds") : running ? t(running.label) : t("Opening your library")}
          <span>
            {syncing
              ? `${percent}%${sync.added > 0 ? ` · +${sync.added.toLocaleString()} ${t("sounds")}` : ""}`
              : `${complete}/${steps.length}`}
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
        {canSkip && onSkip && running && (
          <button type="button" className="text-button preload-skip" onClick={onSkip}>
            {t("Open now; the update finishes in the background")}
          </button>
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

/**
 * Shown on every launch before the app: the newest packs, with those that
 * arrived since the last launch marked, so there is always something new to
 * see on the way in.
 */
export function WhatsNew({ news, onDone }: { news: News; onDone: () => void }) {
  const fresh = news.packs.filter((p) => p.new);
  const title = news.firstVisit
    ? t("Your library is ready")
    : fresh.length > 0 || news.newSounds > 0
      ? t("New since your last visit")
      : t("Latest packs");
  const detail = news.firstVisit
    ? t("The newest packs in R9 CLOUD. Every sound is ready to play.")
    : news.newSounds > 0
      ? `+${news.newSounds.toLocaleString()} ${t("sounds arrived since you last opened R9 CLOUD.")}`
      : t("Nothing new since your last visit. These are the latest packs.");
  return (
    <div className="launch preload news-screen" role="dialog" aria-modal="true" aria-labelledby="news-title">
      <div className="preload-center">
        <div className="news-card">
          <header className="news-head">
            <img src={brand.mark} alt="" className="news-logo" draggable={false} />
            <div>
              <h1 id="news-title">{title}</h1>
              <p>{detail}</p>
            </div>
          </header>
          <ul className="news-grid">
            {news.packs.map((p) => (
              <li key={p.id} className="news-pack">
                <PackArt coverAssetId={p.coverAssetId} name={p.name} color={p.color ?? "mint"} small />
                <div>
                  <strong title={p.name}>{p.name}</strong>
                  <span>
                    {p.count.toLocaleString()} {t("sounds")}
                    {p.new && <em>{t("New")}</em>}
                  </span>
                </div>
              </li>
            ))}
          </ul>
          <footer className="news-foot">
            <button type="button" className="button primary" autoFocus onClick={onDone}>
              {t("Open R9 CLOUD")}
            </button>
          </footer>
        </div>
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
