import { AudioLines, Check, CircleAlert, Cloud, HardDrive, LoaderCircle, Minus, Music4, Piano, RefreshCw, Send, Stethoscope, UserRound, Zap } from "lucide-react";
import { useState, type ReactNode } from "react";
import { call, errorMessage } from "../lib/api";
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

interface CheckResult {
  id: string;
  ok: boolean | null;
  detail: string;
}
const CHECK_TITLES: Record<string, string> = {
  app: "App version",
  "fl-app": "FL Studio program",
  "fl-data": "FL Studio settings folder",
  "fl-versions": "FL Studio versions",
  "midi-driver": "MIDI cable software",
  "midi-ports": "R9 Chords MIDI ports",
  "fl-script": "R9 script in FL Studio",
  "fl-reply": "Answer from FL Studio",
  "model-download": "Model download server",
  disk: "Free space",
  "ai-engine": "AI engine",
};

/** What was found on this computer, step by step, and one button to tell the team. */
function Diagnose() {
  const [checks, setChecks] = useState<CheckResult[] | null>(null);
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState<"" | "check" | "send">("");
  const [message, setMessage] = useState("");
  const run = async (kind: "check" | "send", job: () => Promise<void>) => {
    setBusy(kind);
    setMessage("");
    try {
      await job();
    } catch (e) {
      setMessage(t(errorMessage(e)));
    } finally {
      setBusy("");
    }
  };
  return (
    <>
      {checks && (
        <ul className="ready-list">
          {checks.map((c) => (
            <li key={c.id} className="ready-row" data-state={c.ok === false ? "attention" : c.ok ? "ready" : "optional"}>
              <span className="ready-icon" aria-hidden>
                {c.ok === false ? <CircleAlert size={18} /> : c.ok ? <Check size={18} /> : <Minus size={18} />}
              </span>
              <div className="ready-text">
                <strong>{t(CHECK_TITLES[c.id] ?? c.id)}</strong>
                <span>{t(c.detail)}</span>
              </div>
            </li>
          ))}
        </ul>
      )}
      <label className="form-field">
        {t("What happened? (optional)")}
        <textarea rows={2} maxLength={1000} value={note} onChange={(e) => setNote(e.target.value)} />
      </label>
      <footer className="ready-foot">
        <span role="status">
          {message || t("A report holds this check and what the app did since it opened. No email, password or file is sent.")}
        </span>
        <button type="button" className="button secondary" disabled={!!busy} onClick={() => void run("check", async () => setChecks(await call<CheckResult[]>("system_diagnose")))}>
          {busy === "check" ? <LoaderCircle size={15} className="spin" /> : <Stethoscope size={15} />} {t("Check this computer")}
        </button>
        <button
          type="button"
          className="button primary"
          disabled={!!busy}
          onClick={() =>
            void run("send", async () => {
              await call("send_problem_report", { note });
              setNote("");
              setMessage(t("Report sent"));
            })
          }
        >
          {busy === "send" ? <LoaderCircle size={15} className="spin" /> : <Send size={15} />} {t("Send problem report")}
        </button>
      </footer>
    </>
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
          <span>{t("Something not working? Check this computer, or send the result to the team.")}</span>
        </footer>
        <Diagnose />
      </section>
    </div>
  );
}
