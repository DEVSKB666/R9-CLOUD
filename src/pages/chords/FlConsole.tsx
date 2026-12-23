import { useEffect, useState } from "react";
import { motion, useAnimationControls } from "motion/react";
import { AlertTriangle, LoaderCircle, Piano, RefreshCw, Wand2 } from "lucide-react";
import { isTauri } from "@tauri-apps/api/core";
import { call } from "../../lib/api";
import { t } from "../../lib/i18n";
import { DawBadge } from "./Glyphs";
import { useEffects } from "../../motion/EffectsProvider";
import { acceleratorFromEvent, clashesWithFl, shortcutLabel, type LinkStatus, type RunRecord } from "./useFlLink";


interface Props {
  status: LinkStatus | null;
  busy: boolean;
  last: RunRecord | null;
  onRun: () => void;
  onShortcut: (accelerator: string) => void;
  onChordChannel: (name: string) => void;
  onPauseShortcut: (paused: boolean) => void;
  /** Windows: set the link up (loopMIDI, ports, FL settings). */
  onSetup?: () => void;
  settingUp?: boolean;
}

type Tone = "ok" | "wait" | "off";

function connection(status: LinkStatus | null): { tone: Tone; label: string; hint: string } {
  if (!status) return { tone: "off", label: t("Checking…"), hint: "" };
  if (!status.portReady && status.needsLoopMidi)
    return { tone: "off", label: t("FL Studio link not set up"), hint: t("R9 CLOUD installs loopMIDI, adds its ports and sets up FL Studio for you. Close FL Studio first.") };
  if (!status.portReady) return { tone: "off", label: t("MIDI port not ready"), hint: status.portError ?? "" };
  if (status.fl && (status.seenAgo ?? 99) < 600) {
    if (status.fl.mode !== "menu") return { tone: "wait", label: t("Restart FL Studio once"), hint: t("FL Studio still runs the previous Link script. Restart FL Studio once to load the new one.") };
    return { tone: "ok", label: t("Connected to FL Studio"), hint: "" };
  }
  return {
    tone: "wait",
    label: t("Waiting for FL Studio"),
    hint: t("Open FL Studio. If it was already open before R9-CLOUD, restart it once."),
  };
}

/** The shortcut as big keycaps. Click, then press the new keys (Esc cancels,
 *  Backspace removes it). Keys are read from the whole window: WebKit does not
 *  focus a clicked button, and the current shortcut is paused meanwhile. */
function Keycaps({ value, pressed, onChange, onPause }: { value: string; pressed: number; onChange: (accelerator: string) => void; onPause: (paused: boolean) => void }) {
  const [recording, setRecording] = useState(false);
  const { level } = useEffects();
  const press = useAnimationControls();
  useEffect(() => {
    if (!pressed || level === "off") return;
    void press.start({ y: [0, 5, 0], transition: { duration: 0.32, times: [0, 0.3, 1], ease: "easeOut" } });
  }, [pressed, level, press]);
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
  const keys = shortcutLabel(value).split(" ").filter(Boolean);
  return (
    <button
      className={`fl-keys ${recording ? "is-recording" : ""}`}
      onClick={() => setRecording((r) => !r)}
      aria-label={t("Change the shortcut")}
      aria-pressed={recording}
    >
      <motion.span className="fl-keys-row" animate={press}>
        {recording ? (
          <span className="fl-keys-listen">{t("Press the new keys…")}</span>
        ) : keys.length ? (
          keys.map((key, i) => (
            <kbd key={`${key}${i}`} className={`fl-keycap ${key.length > 1 ? "is-wide" : ""}`}>
              {key}
            </kbd>
          ))
        ) : (
          <span className="fl-keys-listen">{t("No shortcut")}</span>
        )}
      </motion.span>
      <small>{recording ? t("Esc cancels, Backspace removes it") : t("Click to change")}</small>
    </button>
  );
}

/** The page's hero: the key to press in FL Studio, where the chords go, and
 *  whether R9 can reach FL. Nothing to set up in FL itself. */
export function FlConsole({ status, busy, last, onRun, onShortcut, onChordChannel, onPauseShortcut, onSetup, settingUp }: Props) {
  const state = connection(status);
  const ready = state.tone === "ok";
  const channels = (status?.fl?.channels ?? []).filter((name) => name.trim());
  const picked = status?.chordChannel ?? "";
  const shortcut = shortcutLabel(status?.shortcut ?? "");
  const pressed = last?.ok ? last.at : 0;
  const { level } = useEffects();
  const madeName = last?.ok ? last.pattern_name : null;
  const [flIcon, setFlIcon] = useState<string | null>(null);
  // FL is located at once on macOS (the .app in /Applications) but can take a
  // few seconds on Windows (registry, then the running process), so a one-shot
  // fetch at mount missed it there and the logo never appeared. Retry until FL
  // is found and its icon loads, then stop.
  useEffect(() => {
    if (!isTauri() || flIcon) return;
    let alive = true;
    const fetchIcon = () =>
      call<string | null>("chords_fl_icon")
        .then((icon) => {
          if (alive && icon) setFlIcon(icon);
        })
        .catch(() => {});
    void fetchIcon();
    const timer = window.setInterval(() => void fetchIcon(), 2500);
    return () => {
      alive = false;
      window.clearInterval(timer);
    };
  }, [flIcon]);
  return (
    <section className="fl-console" aria-labelledby="fl-console-title">
      <header className="fl-console-head">
        <span className="fl-daw-icon">{flIcon ? <img src={flIcon} alt="" width={32} height={32} /> : <DawBadge />}</span>
        <h2 id="fl-console-title">{t("One key in FL Studio")}</h2>
        <span className={`fl-status is-${state.tone}`} role="status">
          <i aria-hidden="true" />
          {state.label}
        </span>
      </header>

      <div className="fl-console-body">
        <Keycaps value={status?.shortcut ?? ""} pressed={pressed} onChange={onShortcut} onPause={onPauseShortcut} />

        <ol className="fl-flow">
          <li>
            <strong>{t("Write a bass")}</strong>
            <span>{t("in its piano roll in FL Studio")}</span>
          </li>
          <li>
            <strong>
              {t("Press")} <kbd>{shortcut || "…"}</kbd>
            </strong>
            <span>{t("FL Studio can stay in front")}</span>
          </li>
          <li className={madeName ? "is-made" : ""}>
            <strong>{t("A new pattern with the chords")}</strong>
            {madeName ? (
              <motion.span
                key={pressed}
                className="fl-flow-made"
                initial={level === "off" ? false : { opacity: 0, scale: 0.9 }}
                animate={{ opacity: 1, scale: 1 }}
                transition={{ type: "spring", stiffness: 380, damping: 22 }}
              >
                {madeName}
              </motion.span>
            ) : (
              <span>{t("named after the bass, your bass stays as it is")}</span>
            )}
          </li>
        </ol>
      </div>

      <footer className="fl-console-foot">
        <label className="fl-instrument">
          <Piano size={16} aria-hidden="true" />
          <span className="sr-only">{t("Chords instrument")}</span>
          <select aria-label={t("Chords instrument")} value={channels.includes(picked) ? picked : ""} onChange={(e) => onChordChannel(e.target.value)} disabled={!channels.length}>
            <option value="">{t("Instrument: R9 picks one (a pad or keys channel)")}</option>
            {channels.map((name) => (
              <option key={name} value={name}>
                {name}
              </option>
            ))}
          </select>
        </label>
        <button className="button primary fl-run" onClick={onRun} disabled={busy || !ready}>
          {busy ? <LoaderCircle size={16} className="spin" /> : <Wand2 size={16} />}
          {t("Write chords in FL now")}
        </button>
      </footer>

      {(state.hint || status?.menuProblem || status?.shortcutError || (status?.shortcut && clashesWithFl(status.shortcut))) && (
        <div className="fl-notes">
          {state.hint && <p>{state.hint}</p>}
          {status?.needsLoopMidi && !status.portReady && onSetup && (
            <button type="button" className="button primary fl-setup" onClick={onSetup} disabled={settingUp}>
              {settingUp ? <LoaderCircle size={16} className="spin" /> : <Wand2 size={16} />}
              {settingUp ? t("Setting up…") : t("Set up automatically")}
            </button>
          )}
          {/* Port is ready but FL is not replying ("Waiting for FL Studio"):
              give a manual way to rebuild the link and re-arm FL's MIDI device. */}
          {onSetup && status?.portReady && !ready && (
            <button type="button" className="button fl-setup" onClick={onSetup} disabled={settingUp}>
              {settingUp ? <LoaderCircle size={16} className="spin" /> : <RefreshCw size={16} />}
              {settingUp ? t("Setting up…") : t("Reconnect FL Studio")}
            </button>
          )}
          {status?.menuProblem && (
            <p className="is-warn">
              <AlertTriangle size={14} aria-hidden="true" />
              {status.menuProblem}
            </p>
          )}
          {status?.shortcutError && (
            <p className="is-warn">
              <AlertTriangle size={14} aria-hidden="true" />
              {t("This shortcut is taken by another app")}: {status.shortcutError}
            </p>
          )}
          {status?.shortcut && clashesWithFl(status.shortcut) && (
            <p className="is-warn">
              <AlertTriangle size={14} aria-hidden="true" />
              {t("FL Studio uses this shortcut too. Pick another one.")}
            </p>
          )}
        </div>
      )}
    </section>
  );
}
