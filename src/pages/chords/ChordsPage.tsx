import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { isTauri } from "@tauri-apps/api/core";
import {
  AudioWaveform,
  ChevronLeft,
  Coffee,
  Drum,
  Flame,
  Heart,
  Lock,
  Moon,
  Play,
  Send,
  Shuffle,
  SlidersHorizontal,
  Sparkles,
  Speaker,
  Square,
  Sun,
  Upload,
  Zap,
  type LucideIcon,
} from "lucide-react";
import { call, errorMessage } from "../../lib/api";
import { t } from "../../lib/i18n";
import { keyName } from "../../lib/chords/engine";
import { RHYTHMS } from "../../lib/chords/rhythm";
import { STYLE_NAMES } from "../../lib/chords/styles";
import { VOICING_MODES } from "../../lib/chords/voicing";
import { ChordBloom } from "../../components/art";
import { GlassSwitch } from "../../components/glassyui/glass-switch";
import { ChordRoll } from "./ChordRoll";
import { DawShelf } from "./DawShelf";
import { LinkCard } from "./LinkCard";
import { useFlLink } from "./useFlLink";
import { ChordPreview } from "./preview";
import { EXAMPLES, useChords } from "./useChords";
import "./chords.css";

const MIDI_FILE = /\.midi?$/i;
const KEY_NAMES = ["C", "C#/Db", "D", "D#/Eb", "E", "F", "F#/Gb", "G", "G#/Ab", "A", "A#/Bb", "B"];
const SCALES = ["major", "minor", "dorian", "mixolydian", "phrygian", "harmonic minor", "lydian"];
const CHANGES: [string, string][] = [
  ["auto", "Follow the bass"],
  ["note", "Every note"],
  ["beat", "Every beat"],
  ["2beats", "Every 2 beats"],
  ["bar", "Every bar"],
  ["2bars", "Every 2 bars"],
];
const EXTENSIONS: [string, string][] = [
  ["auto", "Style's taste"],
  ["triads", "Triads"],
  ["7ths", "7ths"],
  ["9ths", "9ths"],
];
const STYLE_INFO: Record<string, { short: string; note: string; Icon: LucideIcon }> = {
  Pop: { short: "Pop", note: "Clean triads, I–V–vi–IV moves", Icon: Sparkles },
  "EDM / Future Bass": { short: "EDM", note: "add9 and sus colours, big wide pads", Icon: Zap },
  "Trap / Hip-hop": { short: "Trap", note: "Dark minor loops, chords on the 808", Icon: Drum },
  "R&B / Neo-Soul": { short: "R&B", note: "9ths and 11ths, rootless keys", Icon: Heart },
  "Lo-fi / Jazz": { short: "Lo-fi", note: "maj7 and m9, ii–V–I", Icon: Coffee },
  "House / Deep": { short: "House", note: "m7 and m9 stabs on the offbeat", Icon: Speaker },
};

function useChordDrag(notify: (message: string, error?: boolean) => void) {
  const gesture = useRef<string | null>(null);
  useEffect(() => {
    const release = () => {
      const id = gesture.current;
      if (id) {
        gesture.current = null;
        void call("cancel_sample_drag", { gestureId: id }).catch(() => {});
      }
    };
    window.addEventListener("pointerup", release);
    window.addEventListener("blur", release);
    return () => {
      window.removeEventListener("pointerup", release);
      window.removeEventListener("blur", release);
    };
  }, []);
  return useCallback(
    async (path: string) => {
      const id = crypto.randomUUID();
      gesture.current = id;
      try {
        await call("start_chords_drag", { path, gestureId: id });
      } catch (e) {
        notify(errorMessage(e), true);
      } finally {
        if (gesture.current === id) gesture.current = null;
      }
    },
    [notify],
  );
}

/** A numbered step of the page's single flow: bass → style → listen → send. */
function Step({ n, icon, title, aside, children, className = "" }: { n: number; icon: ReactNode; title: string; aside?: ReactNode; children: ReactNode; className?: string }) {
  return (
    <section className={`chords-step ${className}`} aria-labelledby={`chords-step-${n}`}>
      <header className="chords-step-head">
        <span className="chords-step-n" aria-hidden="true">
          {n}
        </span>
        <span className="chords-step-icon" aria-hidden="true">
          {icon}
        </span>
        <h2 id={`chords-step-${n}`}>{t(title)}</h2>
        {aside && <div className="chords-step-aside">{aside}</div>}
      </header>
      {children}
    </section>
  );
}

export default function ChordsPage({ notify }: { notify: (message: string, error?: boolean) => void }) {
  const chords = useChords(notify);
  const { result, options, setOptions, source } = chords;
  const drag = useChordDrag(notify);
  const link = useFlLink(options, notify);
  const [dropping, setDropping] = useState(false);
  const preview = useMemo(() => new ChordPreview(), []);
  const [progress, setProgress] = useState(-1);
  const bpm = source.bpm ?? 120;

  const totalSeconds = useMemo(() => {
    const ticks = Math.max(result.timing.bar, ...result.bass.map(([, s, l]) => s + l), ...result.events.map((e) => e.time + e.length));
    const bars = Math.ceil(ticks / result.timing.bar - 1e-6);
    return (bars * result.timing.bar * 60) / bpm / result.ppq;
  }, [result, bpm]);

  const stop = useCallback(() => {
    preview.stop();
    setProgress(-1);
  }, [preview]);

  const togglePlay = () => {
    if (preview.playing) return stop();
    preview.onEnd = () => setProgress(-1);
    preview.play(result, bpm, true);
    const tick = () => {
      const position = preview.position();
      if (position < 0) return;
      setProgress(Math.max(0, position / totalSeconds));
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  };

  // A new result while listening: restart so what you hear is what you see.
  useEffect(() => {
    if (!preview.playing) return;
    preview.play(result, bpm, true);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [result]);
  useEffect(() => () => preview.dispose(), [preview]);

  // Space plays or stops when the page has the keyboard.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      if (event.code !== "Space" || target?.closest("input, textarea, select, button, [contenteditable]")) return;
      event.preventDefault();
      document.querySelector<HTMLButtonElement>(".chords-play")?.click();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // Native file drop (real paths), for .mid files.
  useEffect(() => {
    if (!isTauri()) return;
    let unlisten: (() => void) | undefined;
    let alive = true;
    void import("@tauri-apps/api/webview").then(({ getCurrentWebview }) =>
      getCurrentWebview()
        .onDragDropEvent((event) => {
          const payload = event.payload;
          if (payload.type === "enter" || payload.type === "over") setDropping(true);
          else if (payload.type === "leave") setDropping(false);
          else if (payload.type === "drop") {
            setDropping(false);
            const file = payload.paths.find((p) => MIDI_FILE.test(p));
            if (file) void chords.openDroppedFile(file);
            else if (payload.paths.length) notify(t("Drop a MIDI file (.mid) with your bassline."), true);
          }
        })
        .then((f) => {
          if (alive) unlisten = f;
          else f();
        }),
    );
    return () => {
      alive = false;
      unlisten?.();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [notify]);

  const startDrag = useCallback(() => {
    if (chords.filePath) void drag(chords.filePath);
  }, [chords.filePath, drag]);

  const variation = options.variation ?? 0;
  const style = options.style ?? "EDM / Future Bass";
  const spice = options.spice ?? 0;
  const locked = options.strictKey ?? true;
  const mood = options.mood ?? 0;
  const bars = Math.max(1, Math.round((Math.max(...result.bass.map(([, s, l]) => s + l), 0) / result.timing.bar) * 10) / 10);
  const playing = progress >= 0;

  return (
    <div className={`chords-page ${dropping ? "is-dropping" : ""}`}>
      <header className="chords-heading">
        <div className="chords-heading-text">
          <h1>{t("Chords from bass")}</h1>
          <p>{t("Play a bassline, R9 writes the chords for the whole phrase. Hear it here, then send it to your DAW.")}</p>
        </div>
        <ChordBloom size={300} className="art-bloom chords-hero" />
      </header>

      <div className="chords-inputs">
        <Step n={1} icon={<AudioWaveform size={16} />} title="Your bass">
          <button className="chords-drop" onClick={() => void chords.pickMidi()} disabled={!isTauri()}>
            <span className="chords-drop-icon" aria-hidden="true">
              <Upload size={22} />
            </span>
            <span className="chords-drop-text">
              <strong>{source.example ? t("Drop a bass MIDI here") : source.name}</strong>
              <small>{source.example ? t("or click to choose a .mid file") : t("Click to choose another .mid file")}</small>
            </span>
          </button>
          <div className="chords-examples" role="group" aria-label={t("Example bassline")}>
            <span className="chords-label">{t("Or try an example")}</span>
            <div className="chords-example-list">
              {EXAMPLES.map((e) => (
                <button key={e.id} className="chords-chip" aria-pressed={source.example === e.id} onClick={() => chords.setExample(e.id)}>
                  {e.name.split(" · ")[0]}
                </button>
              ))}
            </div>
          </div>
        </Step>

        <Step n={2} icon={<Sparkles size={16} />} title="Style">
          <div className="chords-styles" role="radiogroup" aria-label={t("Style")}>
            {STYLE_NAMES.map((name) => {
              const { short, note, Icon } = STYLE_INFO[name];
              return (
                <button
                  key={name}
                  role="radio"
                  aria-checked={style === name}
                  className="chords-style"
                  onClick={() => setOptions({ style: name, voicing: null, variation: 0 })}
                  title={`${name}: ${t(note)}`}
                >
                  <Icon size={20} aria-hidden="true" />
                  <strong>{short}</strong>
                  <small>{t(note)}</small>
                </button>
              );
            })}
          </div>
          <label className="chords-lock">
            <span className="chords-lock-icon" aria-hidden="true">
              <Lock size={16} />
            </span>
            <span>
              <strong>{t("Lock to key")}</strong>
              <small>{locked ? t("Only chords from the song's key. Never out of key.") : t("Off: Spice may add chords from outside the key.")}</small>
            </span>
            <GlassSwitch checked={locked} onCheckedChange={(v) => setOptions({ strictKey: v, variation: 0 })} aria-label={t("Lock to key")} />
          </label>
          <div className="chords-dials">
            <label className={`chords-dial ${locked ? "is-disabled" : ""}`}>
              <span className="chords-dial-label">
                <Flame size={15} aria-hidden="true" />
                {t("Spice")}
                <em>{locked ? t("Locked to key") : spice < 0.3 ? t("In key") : spice < 0.65 ? t("Borrowed and secondary chords") : t("Jazz substitutes")}</em>
              </span>
              <input className="chords-range" type="range" min={0} max={1} step={0.05} value={spice} disabled={locked} onChange={(e) => setOptions({ spice: Number(e.target.value), variation: 0 })} />
            </label>
            <label className="chords-dial">
              <span className="chords-dial-label">
                {mood < 0 ? <Moon size={15} aria-hidden="true" /> : <Sun size={15} aria-hidden="true" />}
                {t("Mood")}
                <em>{mood < -0.2 ? t("Darker") : mood > 0.2 ? t("Brighter") : t("Neutral")}</em>
              </span>
              <input className="chords-range" type="range" min={-1} max={1} step={0.1} value={mood} onChange={(e) => setOptions({ mood: Number(e.target.value), variation: 0 })} />
            </label>
          </div>
        </Step>
      </div>

      <Step
        n={3}
        icon={<Play size={15} />}
        title="Listen and pick"
        className="is-stage"
        aside={
          <dl className="chords-facts">
            <div>
              <dt>{t("Key")}</dt>
              <dd>{keyName(result.key) || "–"}</dd>
            </div>
            <div>
              <dt>{t("Length")}</dt>
              <dd>
                {bars} {t("bars")}
              </dd>
            </div>
            <div>
              <dt>{t("Tempo")}</dt>
              <dd>{Math.round(bpm)} BPM</dd>
            </div>
          </dl>
        }
      >
        <ChordRoll result={result} progress={progress} />
        <div className="chords-transport">
          <button className="chords-play" onClick={togglePlay} aria-label={playing ? t("Stop") : t("Play")} disabled={!result.events.length}>
            {playing ? <Square size={18} fill="currentColor" /> : <Play size={20} fill="currentColor" />}
          </button>
          <span className="chords-play-label">{playing ? t("Playing…") : t("Play (Space)")}</span>
          <div className="chords-variation">
            <button className="icon-button" onClick={() => setOptions({ variation: Math.max(0, variation - 1) })} disabled={variation === 0} aria-label={t("Previous idea")}>
              <ChevronLeft size={17} />
            </button>
            <span>{variation === 0 ? t("Best fit") : `${t("Idea")} ${variation + 1}`}</span>
            <button className="button secondary chords-another" onClick={() => setOptions({ variation: Math.min(9, variation + 1) })} disabled={variation === 9}>
              <Shuffle size={15} />
              {t("Try another idea")}
            </button>
          </div>
        </div>

        <details className="chords-more">
          <summary>
            <SlidersHorizontal size={15} aria-hidden="true" />
            {t("More settings")}
          </summary>
          <div className="chords-more-grid">
            <label className="chords-field">
              <span className="chords-label">{t("Key")}</span>
              <select className="chords-input" value={options.keyRoot ?? ""} onChange={(e) => setOptions({ keyRoot: e.target.value === "" ? null : Number(e.target.value) })}>
                <option value="">{t("Auto")}</option>
                {KEY_NAMES.map((k, i) => (
                  <option key={k} value={i}>
                    {k}
                  </option>
                ))}
              </select>
            </label>
            <label className="chords-field">
              <span className="chords-label">{t("Scale")}</span>
              <select className="chords-input" value={options.keyMode ?? ""} onChange={(e) => setOptions({ keyMode: e.target.value || null })}>
                <option value="">{t("Auto")}</option>
                {SCALES.map((s) => (
                  <option key={s} value={s}>
                    {s}
                  </option>
                ))}
              </select>
            </label>
            <label className="chords-field">
              <span className="chords-label">{t("Chord change")}</span>
              <select className="chords-input" value={options.change ?? "auto"} onChange={(e) => setOptions({ change: e.target.value })}>
                {CHANGES.map(([v, label]) => (
                  <option key={v} value={v}>
                    {t(label)}
                  </option>
                ))}
              </select>
            </label>
            <label className="chords-field">
              <span className="chords-label">{t("Rhythm")}</span>
              <select className="chords-input" value={options.rhythm ?? ""} onChange={(e) => setOptions({ rhythm: e.target.value || null })}>
                <option value="">{t("Style default")}</option>
                {RHYTHMS.map((r) => (
                  <option key={r} value={r}>
                    {t(r)}
                  </option>
                ))}
              </select>
            </label>
            <label className="chords-field">
              <span className="chords-label">{t("Voicing")}</span>
              <select className="chords-input" value={options.voicing ?? ""} onChange={(e) => setOptions({ voicing: e.target.value || null })}>
                <option value="">{t("Style default")}</option>
                {VOICING_MODES.map((v) => (
                  <option key={v} value={v}>
                    {t(`${v} voicing`)}
                  </option>
                ))}
              </select>
            </label>
            <label className="chords-field">
              <span className="chords-label">{t("Extensions")}</span>
              <select className="chords-input" value={options.extensions ?? "auto"} onChange={(e) => setOptions({ extensions: e.target.value })}>
                {EXTENSIONS.map(([v, label]) => (
                  <option key={v} value={v}>
                    {t(label)}
                  </option>
                ))}
              </select>
            </label>
            <label className="chords-field">
              <span className="chords-label">{t("Notes per chord")}</span>
              <select className="chords-input" value={options.voices ?? 4} onChange={(e) => setOptions({ voices: Number(e.target.value) })}>
                {[3, 4, 5, 6].map((n) => (
                  <option key={n} value={n}>
                    {n}
                  </option>
                ))}
              </select>
            </label>
            <label className="chords-field">
              <span className="chords-label chords-label-row">
                {t("Register")}
                <em>{options.register ?? 67}</em>
              </span>
              <input className="chords-range" type="range" min={52} max={80} step={1} value={options.register ?? 67} onChange={(e) => setOptions({ register: Number(e.target.value) })} />
            </label>
            <label className="chords-switch">
              <span>
                <strong>{t("Put the bass in the MIDI file too")}</strong>
                <small>{t("Off: the file holds only the chords.")}</small>
              </span>
              <GlassSwitch checked={chords.includeBass} onCheckedChange={chords.setIncludeBass} aria-label={t("Put the bass in the MIDI file too")} />
            </label>
          </div>
        </details>
      </Step>

      <Step n={4} icon={<Send size={15} />} title="Send to your DAW">
        <DawShelf
          daws={chords.daws}
          fl={chords.fl}
          ready={!!chords.filePath}
          onOpen={(daw) => void chords.openInDaw(daw)}
          onInstallFl={() => void chords.installFl()}
          onDragStart={startDrag}
          onSave={() => void chords.saveMidi()}
          onReveal={() => void chords.reveal()}
          onRefresh={() => void chords.refreshDaws()}
        />
        {chords.daws?.some((d) => d.id === "fl-studio" && d.installed) && (
          <LinkCard
            status={link.status}
            busy={link.busy}
            onRun={() => void link.run()}
            onPing={() => void link.ping()}
            onInstall={() => void link.install()}
            onShortcut={(accelerator) => void link.setShortcut(accelerator)}
            onChordChannel={(name) => void link.setChordChannel(name)}
            onAllowKeys={() => void link.allowKeys()}
            onNewPattern={(on) => void link.setNewPattern(on)}
            onPauseShortcut={link.pauseShortcut}
          />
        )}
      </Step>

      {dropping && (
        <div className="chords-drop-hint" aria-live="polite">
          {t("Drop the bass MIDI to write chords for it")}
        </div>
      )}
    </div>
  );
}
