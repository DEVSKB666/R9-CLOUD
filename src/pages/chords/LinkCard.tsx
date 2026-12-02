import { useEffect, useState } from "react";
import { GlassSwitch } from "../../components/glassyui/glass-switch";
import { AlertTriangle, Cable, Check, Download, Keyboard, LoaderCircle, MousePointerClick, Piano, RefreshCw, ShieldCheck, Wand2 } from "lucide-react";
import { t } from "../../lib/i18n";
import { acceleratorFromEvent, clashesWithFl, shortcutLabel, type LinkStatus } from "./useFlLink";

const MAC = typeof navigator !== "undefined" && /Mac/i.test(navigator.platform || navigator.userAgent);
/** FL Studio's own "Run last script again". */
const FL_RERUN = MAC ? "⌘ ⌥ Y" : "Ctrl Alt Y";

interface Props {
  status: LinkStatus | null;
  busy: boolean;
  onRun: () => void;
  onPing: () => void;
  onInstall: () => void;
  onShortcut: (accelerator: string) => void;
  onChordChannel: (name: string) => void;
  onAllowKeys: () => void;
  onNewPattern: (on: boolean) => void;
  onPauseShortcut: (paused: boolean) => void;
}

function connection(status: LinkStatus | null): { tone: "ok" | "wait" | "off"; label: string } {
  if (!status) return { tone: "off", label: t("Checking…") };
  if (!status.portReady) return { tone: "off", label: t("MIDI port not ready") };
  if (status.fl && (status.seenAgo ?? 99) < 600) return { tone: "ok", label: t("Connected to FL Studio") };
  return { tone: "wait", label: t("Waiting for FL Studio") };
}

/** Record a shortcut: click, then press the keys (Esc cancels, Backspace
 *  clears). Keys are read from the whole window: WebKit does not focus a
 *  clicked button, and the current shortcut is paused so it cannot swallow them. */
function ShortcutRecorder({ value, onChange, onPause }: { value: string; onChange: (accelerator: string) => void; onPause: (paused: boolean) => void }) {
  const [recording, setRecording] = useState(false);
  useEffect(() => {
    if (!recording) return;
    onPause(true);
    const stop = () => {
      setRecording(false);
      onPause(false);
    };
    const onKey = (event: KeyboardEvent) => {
      event.preventDefault();
      event.stopPropagation();
      if (event.key === "Escape") return stop();
      if (event.key === "Backspace" || event.key === "Delete") {
        setRecording(false);
        return onChange("");
      }
      const accelerator = acceleratorFromEvent(event);
      if (!accelerator) return;
      setRecording(false);
      onChange(accelerator); // saving registers it again
    };
    const timer = window.setTimeout(stop, 15000);
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [recording, onChange, onPause]);
  return (
    <button
      className={`link-shortcut ${recording ? "is-recording" : ""}`}
      onClick={() => setRecording((r) => !r)}
      aria-label={t("Change the shortcut")}
      aria-pressed={recording}
    >
      <Keyboard size={15} />
      {recording ? <span>{t("Press the new keys…")}</span> : <kbd>{shortcutLabel(value) || t("No shortcut")}</kbd>}
    </button>
  );
}

export function LinkCard({ status, busy, onRun, onPing, onInstall, onShortcut, onChordChannel, onAllowKeys, onNewPattern, onPauseShortcut }: Props) {
  const state = connection(status);
  const connected = state.tone === "ok";
  const oldScript = connected && status?.fl?.mode !== "cut-paste";
  const channels = (status?.fl?.channels ?? []).filter((name) => name.trim());
  const picked = status?.chordChannel ?? "";
  const last = status?.lastRun;
  const shortcut = shortcutLabel(status?.shortcut ?? "");
  return (
    <section className="link-card" aria-labelledby="link-title">
      <header className="link-head">
        <span className="link-icon" aria-hidden="true">
          <Cable size={18} />
        </span>
        <span className="link-title">
          <h3 id="link-title">{t("FL Studio Link")}</h3>
          <small>{t("One key: chords from the bass pattern go into the next pattern")}</small>
        </span>
        <span className={`link-pill is-${state.tone}`}>
          <i aria-hidden="true" />
          {state.label}
        </span>
      </header>

      <ol className="link-how">
        <li>
          <MousePointerClick size={15} aria-hidden="true" />
          <span>
            {t("First time only: in the bass piano roll choose Tools > Scripts > R9 Chords to Next Pattern.")}
          </span>
        </li>
        <li>
          <Keyboard size={15} aria-hidden="true" />
          <span>
            {t("After that, play your bass and press")} <kbd>{shortcut || t("No shortcut")}</kbd> {t("(or FL's own")} <kbd>{FL_RERUN}</kbd>{t(").")}
          </span>
        </li>
      </ol>

      <div className="link-grid">
        <label className="link-field">
          <span className="chords-label">
            <Piano size={13} aria-hidden="true" /> {t("Chords instrument")}
          </span>
          <select className="chords-input" value={channels.includes(picked) ? picked : ""} onChange={(e) => onChordChannel(e.target.value)}>
            <option value="">{t("Auto (a pad/keys channel, else the one after the bass)")}</option>
            {channels.map((name) => (
              <option key={name} value={name}>
                {name}
              </option>
            ))}
          </select>
        </label>
        <div className="link-field">
          <span className="chords-label">{t("Shortcut")}</span>
          <ShortcutRecorder value={status?.shortcut ?? ""} onChange={onShortcut} onPause={onPauseShortcut} />
        </div>
      </div>

      <label className="chords-switch link-switch">
        <span>
          <strong>{t("New pattern every press")}</strong>
          <small>
            {status?.newPattern ?? true ? t("Bass Chords, Bass Chords 2, Bass Chords 3…") : t("Off: each press replaces the chords in Bass Chords.")}
          </small>
        </span>
        <GlassSwitch checked={status?.newPattern ?? true} onCheckedChange={onNewPattern} aria-label={t("New pattern every press")} />
      </label>

      <div className="link-actions">
        <button className="button primary link-run" onClick={onRun} disabled={busy || !connected || oldScript}>
          {busy ? <LoaderCircle size={16} className="spin" /> : <Wand2 size={16} />}
          {t("Write chords in FL now")}
        </button>
        {MAC && status && !status.canPressKeys && (
          <button className="button secondary" onClick={onAllowKeys}>
            <ShieldCheck size={15} />
            {t("Allow R9 to press the key in FL")}
          </button>
        )}
      </div>

      {oldScript && <p className="link-warn"><AlertTriangle size={14} />{t("FL Studio still runs the previous Link script. Restart FL Studio once to load the new one.")}</p>}
      {status?.shortcutError && <p className="link-warn"><AlertTriangle size={14} />{t("This shortcut is taken by another app")}: {status.shortcutError}</p>}
      {status?.shortcut && clashesWithFl(status.shortcut) && <p className="link-warn"><AlertTriangle size={14} />{t("FL Studio uses this shortcut too. Pick another one.")}</p>}
      {last && (
        <p className={`link-last ${last.ok ? "is-ok" : "is-error"}`}>
          {last.ok ? <Check size={14} /> : <AlertTriangle size={14} />}
          {last.ok ? `${last.pattern_name}${last.channel ? ` · ${last.channel}` : ""}: ${(last.chords ?? []).join(" – ")}` : last.message}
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
