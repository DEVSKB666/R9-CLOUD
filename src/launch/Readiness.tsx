import { AudioLines, Check, FolderOpen, CircleAlert, Cloud, HardDrive, LoaderCircle, Minus, Music4, Piano, RefreshCw, UserRound, Zap } from "lucide-react";
import type { ReactNode } from "react";
import { call } from "../lib/api";
import { t } from "../lib/i18n";
import { brand } from "./members";
import { markReady, useReadiness, type Item, type ItemId } from "./checks";
import "./launch.css";

const ICONS: Record<ItemId, ReactNode> = {
  account: <UserRound size={18} />,
  storage: <HardDrive size={18} />,
  server: <Cloud size={18} />,
  stems: <AudioLines size={18} />,
  chords: <Music4 size={18} />,
  fl: <Piano size={18} />,
  cache: <Zap size={18} />,
};

function StateMark({ item }: { item: Item }) {
  switch (item.state) {
    case "ready":
      return <Check size={15} aria-label={t("Ready")} />;
    case "attention":
      return <CircleAlert size={15} aria-label={t("Needs attention")} />;
    case "checking":
    case "working":
      return <LoaderCircle size={15} className="spin" aria-label={t("Working")} />;
    default:
      return <Minus size={15} aria-label={t("Optional")} />;
  }
}

/** The checklist: one row per part of the app, with its own button and progress. */
export function ReadinessList({ items }: { items: Item[] }) {
  return (
    <ul className="ready-list">
      {items.map((item) => (
        <li key={item.id} className="ready-row" data-state={item.state}>
          <span className="ready-icon" aria-hidden>
            {ICONS[item.id]}
          </span>
          <div className="ready-text">
            <strong>
              {item.title}
              <span className="ready-mark">
                <StateMark item={item} />
              </span>
            </strong>
            <span>{item.detail}</span>
            {item.state === "working" && (
              <div className="ready-progress" aria-hidden>
                <i className={item.progress == null ? "indeterminate" : ""} style={item.progress == null ? undefined : { width: `${Math.round(item.progress * 100)}%` }} />
              </div>
            )}
          </div>
          {item.actions.length > 0 && (
            <div className="ready-actions">
              {item.actions.map((a) => (
                <button key={a.label} type="button" className={`button ${a.primary ? "primary" : "secondary"}`} onClick={a.run}>
                  {a.label}
                </button>
              ))}
            </div>
          )}
        </li>
      ))}
    </ul>
  );
}

function summary(items: Item[]) {
  const ready = items.filter((i) => i.state === "ready").length;
  const attention = items.filter((i) => i.state === "attention").length;
  const counted = items.filter((i) => i.state !== "unsupported").length;
  return { ready, attention, counted };
}

/** Before the app opens on first run and after an update: what is ready, what is optional, what needs a hand. */
export function ReadinessScreen({ onDone }: { onDone: () => void }) {
  const { items, refresh, busy } = useReadiness();
  const { ready, attention, counted } = summary(items);
  const finish = () => {
    markReady();
    onDone();
  };
  return (
    <div className="launch ready-screen" role="dialog" aria-modal="true" aria-labelledby="ready-title">
      <div className="ready-card">
        <header className="ready-head">
          <img src={brand.mark} alt="" className="ready-logo" draggable={false} />
          <div>
            <h1 id="ready-title">{t("Getting R9 CLOUD ready")}</h1>
            <p aria-live="polite">
              {ready} {t("of")} {counted} {t("ready")}
              {attention > 0 && `. ${attention} ${t("need a look; none of them stop you from starting.")}`}
            </p>
          </div>
          <button type="button" className="icon-button" aria-label={t("Check again")} onClick={refresh}>
            <RefreshCw size={16} />
          </button>
        </header>
        <ReadinessList items={items} />
        <footer className="ready-foot">
          <span>{busy ? t("Downloads keep going after you start.") : t("You can come back to this in Settings.")}</span>
          <button type="button" className="button primary" onClick={finish}>
            {t("Start using R9 CLOUD")}
          </button>
        </footer>
      </div>
    </div>
  );
}

/** Settings → System check: the same list, any time. */
export function ReadinessPanel() {
  const { items, refresh } = useReadiness();
  const { ready, counted } = summary(items);
  return (
    <div className="settings-panel">
      <section className="ready-card in-settings">
        <header className="ready-head">
          <div>
            <h2>{t("System check")}</h2>
            <p aria-live="polite">
              {ready} {t("of")} {counted} {t("ready")}
            </p>
          </div>
          <button type="button" className="button secondary" onClick={refresh}>
            <RefreshCw size={15} /> {t("Check again")}
          </button>
        </header>
        <ReadinessList items={items} />
        <footer className="ready-foot">
          <span>{t("Something not working? Send the log file to support.")}</span>
          <button type="button" className="button secondary" onClick={() => void call("open_logs_folder").catch(() => {})}>
            <FolderOpen size={15} /> {t("Open log folder")}
          </button>
        </footer>
      </section>
    </div>
  );
}
