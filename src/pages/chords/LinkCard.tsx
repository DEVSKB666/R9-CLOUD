import { useState } from "react";
import { AlertTriangle, Cable, Check, Download, Keyboard, LoaderCircle, RefreshCw, Wand2 } from "lucide-react";
import { t } from "../../lib/i18n";
import { acceleratorFromEvent, clashesWithFl, shortcutLabel, type LinkStatus } from "./useFlLink";

const MAC = typeof navigator !== "undefined" && /Mac/i.test(navigator.platform || navigator.userAgent);

interface Props {
  status: LinkStatus | null;
  busy: boolean;
  onRun: () => void;
  onPing: () => void;
  onInstall: () => void;
  onShortcut: (accelerator: string) => void;
}

function connection(status: LinkStatus | null): { tone: "ok" | "wait" | "off"; label: string } {
  if (!status) return { tone: "off", label: t("Checking…") };
  if (!status.portReady) return { tone: "off", label: t("MIDI port not ready") };
  if (status.fl && (status.seenAgo ?? 99) < 600) return { tone: "ok", label: t("Connected to FL Studio") };
  return { tone: "wait", label: t("Waiting for FL Studio") };
}

/** Record a shortcut: focus, press the keys; Esc cancels, Backspace clears. */
function ShortcutRecorder({ value, onChange }: { value: string; onChange: (accelerator: string) => void }) {
  const [recording, setRecording] = useState(false);
  const [draft, setDraft] = useState<string | null>(null);
  return (
    <button
      className={`link-shortcut ${recording ? "is-recording" : ""}`}
      onClick={() => {
        setRecording(true);
        setDraft(null);
      }}
      onBlur={() => setRecording(false)}
      onKeyDown={(event) => {
        if (!recording) return;
        event.preventDefault();
        if (event.key === "Escape") return setRecording(false);
        if (event.key === "Backspace" || event.key === "Delete") {
          setRecording(false);
          return onChange("");
        }
        const accelerator = acceleratorFromEvent(event);
        if (!accelerator) return;
        setDraft(accelerator);
        setRecording(false);
        onChange(accelerator);
      }}
      aria-label={t("Change the shortcut")}
    >
      <Keyboard size={15} />
      {recording ? <span>{t("Press the new keys…")}</span> : <kbd>{shortcutLabel(draft ?? value) || t("No shortcut")}</kbd>}
    </button>
  );
}

export function LinkCard({ status, busy, onRun, onPing, onInstall, onShortcut }: Props) {
  const state = connection(status);
  const connected = state.tone === "ok";
  const cannotAutomate = !!status?.fl && (!status.fl.ilmcp || !status.fl.runPRScript);
  const last = status?.lastRun;
  return (
    <section className="link-card" aria-labelledby="link-title">
      <header className="link-head">
        <span className="link-icon" aria-hidden="true">
          <Cable size={18} />
        </span>
        <span className="link-title">
          <h3 id="link-title">{t("FL Studio Link")}</h3>
          <small>{t("One shortcut: chords from the bass pattern go into the next pattern")}</small>
        </span>
        <span className={`link-pill is-${state.tone}`}>
          <i aria-hidden="true" />
          {state.label}
        </span>
      </header>

      <div className="link-actions">
        <button className="button primary link-run" onClick={onRun} disabled={busy || !connected || cannotAutomate}>
          {busy ? <LoaderCircle size={16} className="spin" /> : <Wand2 size={16} />}
          {t("Write chords in FL now")}
        </button>
        <div className="link-shortcut-row">
          <span className="chords-label">{t("Shortcut")}</span>
          <ShortcutRecorder value={status?.shortcut ?? ""} onChange={onShortcut} />
        </div>
      </div>
      {status?.shortcutError && <p className="link-warn"><AlertTriangle size={14} />{t("This shortcut is taken by another app")}: {status.shortcutError}</p>}
      {status?.shortcut && clashesWithFl(status.shortcut) && <p className="link-warn"><AlertTriangle size={14} />{t("FL Studio uses this shortcut too. Pick another one.")}</p>}
      {cannotAutomate && (
        <p className="link-warn">
          <AlertTriangle size={14} />
          {t("This FL Studio version does not let scripts run the piano roll script, so the automatic link cannot work. Use R9 Bass to Chords in the piano roll instead.")}
        </p>
      )}
      {last && (
        <p className={`link-last ${last.ok ? "is-ok" : "is-error"}`}>
          {last.ok ? <Check size={14} /> : <AlertTriangle size={14} />}
          {last.ok ? `${last.pattern_name}: ${(last.chords ?? []).join(" – ")}` : last.message}
        </p>
      )}

      {connected && !cannotAutomate && (
        <p className="link-ready">
          <Check size={15} />
          <span>
            {t("Ready. In FL Studio, open your bass pattern and press")} <kbd>{shortcutLabel(status?.shortcut ?? "") || t("No shortcut")}</kbd>
          </span>
        </p>
      )}

      <details className="link-setup">
        <summary>{connected ? t("Connection details") : t("Not connected yet?")}</summary>
        <ol>
          {MAC ? (
            <li>{t("Open R9-CLOUD first, then FL Studio. If FL Studio was already open, restart it once.")}</li>
          ) : (
            <li>{t("Windows: install loopMIDI and create two ports named \"R9 Chords\" and \"R9 Chords Reply\", then restart FL Studio.")}</li>
          )}
          <li>{t("Still nothing: in FL Studio, Options > MIDI settings, select the \"R9 Chords\" input and set Controller type to \"R9 Chords Link\".")}</li>
          <li>
            <span>{t("Test the connection.")}</span>
            <button className="button secondary" onClick={onPing} disabled={busy}>
              <RefreshCw size={15} />
              {t("Test")}
            </button>
            <button className="button secondary" onClick={onInstall} disabled={busy}>
              <Download size={15} />
              {status?.scriptUpToDate ? t("Reinstall") : t("Install")}
            </button>
          </li>
        </ol>
        {status?.portError && <p className="link-warn"><AlertTriangle size={14} />{status.portError}</p>}
      </details>
    </section>
  );
}
