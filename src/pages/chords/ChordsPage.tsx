import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { ChevronLeft, ChevronRight, FileMusic, Play, Square } from "lucide-react";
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
import { FlPanel } from "./FlPanel";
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
const STYLE_NOTES: Record<string, string> = {
  Pop: "Clean triads, I–V–vi–IV moves",
  "EDM / Future Bass": "add9 and sus colours, big wide pads",
  "Trap / Hip-hop": "Dark minor loops, chords on the 808",
  "R&B / Neo-Soul": "9ths and 11ths, rootless keys",
  "Lo-fi / Jazz": "maj7 and m9, ii–V–I",
  "House / Deep": "m7 and m9 stabs on the offbeat",
};
type Tab = "write" | "fl";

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

export default function ChordsPage({ notify }: { notify: (message: string, error?: boolean) => void }) {
  const chords = useChords(notify);
  const { result, options, setOptions, source } = chords;
  const drag = useChordDrag(notify);
  const [tab, setTab] = useState<Tab>("write");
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
  useEffect(() => {
    if (tab !== "write") stop();
  }, [tab, stop]);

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
            if (file) {
              setTab("write");
              void chords.openDroppedFile(file);
            } else if (payload.paths.length) notify(t("Drop a MIDI file (.mid) with your bassline."), true);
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
  const spice = options.spice ?? 0.25;
  const mood = options.mood ?? 0;
  const bars = Math.max(1, Math.round((Math.max(...result.bass.map(([, s, l]) => s + l), 0) / result.timing.bar) * 10) / 10);
  const flDaw = chords.daws?.find((d) => d.id === "fl-studio");
  const playing = progress >= 0;

  return (
    <div className={`chords-page ${dropping ? "is-dropping" : ""}`}>
      <header className="chords-heading">
        <div className="chords-heading-text">
          <h1>{t("Chords from bass")}</h1>
          <p>{t("Play a bassline, R9 writes the chords for the whole phrase. Hear it here, then send it to your DAW.")}</p>
          <div className="chords-tabs" role="tablist" aria-label={t("Chords from bass")}>
            {(
              [
                ["write", t("Write chords")],
                ["fl", t("In FL Studio")],
              ] as const
            ).map(([id, label]) => (
              <button
                key={id}
                id={`chords-tab-${id}`}
                role="tab"
                aria-selected={tab === id}
                aria-controls={`chords-panel-${id}`}
                tabIndex={tab === id ? 0 : -1}
                onClick={() => setTab(id)}
                onKeyDown={(e) => {
                  if (e.key === "ArrowRight" || e.key === "ArrowLeft") {
                    const next = tab === "write" ? "fl" : "write";
                    setTab(next);
                    document.getElementById(`chords-tab-${next}`)?.focus();
                  }
                }}
              >
                {label}
                {id === "fl" && chords.fl?.upToDate && <em>✓</em>}
              </button>
            ))}
          </div>
        </div>
        <ChordBloom size={330} className="art-bloom chords-hero" />
      </header>

      {tab === "fl" ? (
        <div id="chords-panel-fl" role="tabpanel" aria-labelledby="chords-tab-fl">
          <FlPanel
            fl={flDaw}
            script={chords.fl}
            scanning={chords.daws === null}
            onInstall={() => void chords.installFl()}
            onOpen={(daw) => void chords.openInDaw({ ...daw, opensMidi: false })}
          />
        </div>
      ) : (
        <div className="chords-grid" id="chords-panel-write" role="tabpanel" aria-labelledby="chords-tab-write">
          <aside className="chords-side">
            <div className="chords-options">
              <div className="chords-field">
                <span className="chords-label">{t("Bass")}</span>
                <button className="chords-file" onClick={() => void chords.pickMidi()} disabled={!isTauri()}>
                  <FileMusic size={16} />
                  <span>{source.example ? t("Open bass MIDI") : source.name}</span>
                </button>
                <select
                  className="chords-input"
                  aria-label={t("Example bassline")}
                  value={source.example ?? ""}
                  onChange={(e) => e.target.value && chords.setExample(e.target.value)}
                >
                  {!source.example && <option value="">{t("Your MIDI file")}</option>}
                  {EXAMPLES.map((e) => (
                    <option key={e.id} value={e.id}>
                      {t("Example")}: {e.name}
                    </option>
                  ))}
                </select>
              </div>

              <fieldset className="chords-field">
                <legend className="chords-label">{t("Style")}</legend>
                <div className="chords-styles" role="radiogroup" aria-label={t("Style")}>
                  {STYLE_NAMES.map((name) => (
                    <button
                      key={name}
                      role="radio"
                      aria-checked={style === name}
                      className="chords-style"
                      onClick={() => setOptions({ style: name, voicing: null, rhythm: null, variation: 0 })}
                      title={t(STYLE_NOTES[name])}
                    >
                      <strong>{name}</strong>
                      <small>{t(STYLE_NOTES[name])}</small>
                    </button>
                  ))}
                </div>
              </fieldset>

              <label className="chords-field">
                <span className="chords-label chords-label-row">
                  {t("Spice")}
                  <em>{spice < 0.3 ? t("In key") : spice < 0.65 ? t("Borrowed and secondary chords") : t("Jazz substitutes")}</em>
                </span>
                <input className="chords-range" type="range" min={0} max={1} step={0.05} value={spice} onChange={(e) => setOptions({ spice: Number(e.target.value), variation: 0 })} />
              </label>

              <label className="chords-field">
                <span className="chords-label chords-label-row">
                  {t("Mood")}
                  <em>{mood < -0.2 ? t("Darker") : mood > 0.2 ? t("Brighter") : t("Neutral")}</em>
                </span>
                <input className="chords-range" type="range" min={-1} max={1} step={0.1} value={mood} onChange={(e) => setOptions({ mood: Number(e.target.value), variation: 0 })} />
              </label>

              <details className="chords-more">
                <summary>{t("More settings")}</summary>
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
                </div>
              </details>

              <label className="chords-switch">
                <span>
                  <strong>{t("Put the bass in the MIDI file too")}</strong>
                  <small>{t("Off: the file holds only the chords.")}</small>
                </span>
                <GlassSwitch checked={chords.includeBass} onCheckedChange={chords.setIncludeBass} aria-label={t("Put the bass in the MIDI file too")} />
              </label>

              <button className={`button ${playing ? "secondary" : "primary"} chords-go`} onClick={togglePlay} disabled={!result.events.length}>
                {playing ? <Square size={14} fill="currentColor" /> : <Play size={15} fill="currentColor" />}
                {playing ? t("Stop") : t("Listen")}
              </button>
            </div>
          </aside>

          <section className="chords-main" aria-label={t("Result")}>
            <div className="chords-stage">
              <ChordRoll result={result} progress={progress} />
              <div className="chords-transport">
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
                <div className="chords-variation" role="group" aria-label={t("Variation")}>
                  <button className="icon-button" onClick={() => setOptions({ variation: Math.max(0, variation - 1) })} disabled={variation === 0} aria-label={t("Previous idea")}>
                    <ChevronLeft size={16} />
                  </button>
                  <span>{variation === 0 ? t("Best fit") : `${t("Idea")} ${variation + 1}`}</span>
                  <button className="icon-button" onClick={() => setOptions({ variation: Math.min(9, variation + 1) })} disabled={variation === 9} aria-label={t("Try another idea")}>
                    <ChevronRight size={16} />
                  </button>
                </div>
              </div>
            </div>

            <DawShelf
              daws={chords.daws}
              ready={!!chords.filePath}
              onOpen={(daw) => void chords.openInDaw(daw)}
              onDragStart={startDrag}
              onSave={() => void chords.saveMidi()}
              onReveal={() => void chords.reveal()}
              onRefresh={() => void chords.refreshDaws()}
            />
          </section>
        </div>
      )}

      {dropping && (
        <div className="chords-drop-hint" aria-live="polite">
          {t("Drop the bass MIDI to write chords for it")}
        </div>
      )}
    </div>
  );
}
