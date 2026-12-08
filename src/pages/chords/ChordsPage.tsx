import { useState, type CSSProperties, type ReactNode } from "react";
import { AnimatePresence, motion } from "motion/react";
import {
  AlertTriangle,
  Check,
  ChevronDown,
  Coffee,
  Disc3,
  Drum,
  Flame,
  Heart,
  History,
  Lock,
  Moon,
  RotateCcw,
  Sparkles,
  Speaker,
  Sun,
  Zap,
  type LucideIcon,
} from "lucide-react";
import { t } from "../../lib/i18n";
import { RHYTHMS } from "../../lib/chords/rhythm";
import { STYLE_NAMES } from "../../lib/chords/styles";
import { VOICING_MODES } from "../../lib/chords/voicing";
import { ChordBloom } from "../../components/art";
import { GlassSwitch } from "../../components/glassyui/glass-switch";
import { AnimatedList } from "../../components/reactbits";
import { useEffects } from "../../motion/EffectsProvider";
import { FlConsole } from "./FlConsole";
import { ChangeGlyph, RhythmGlyph } from "./Glyphs";
import { PreviewCard } from "./PreviewCard";
import { SongCard } from "./song/SongCard";
import { useChordSettings } from "./useChordSettings";
import { runMessage, useFlLink, type RunRecord } from "./useFlLink";
import "./chords.css";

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
  Basic: { short: "Basic", note: "The key's chord on every bass note, never off key", Icon: Disc3 },
  Pop: { short: "Pop", note: "Clean triads, I–V–vi–IV moves", Icon: Sparkles },
  "EDM / Future Bass": { short: "EDM", note: "add9 and sus colours, big wide pads", Icon: Zap },
  "Trap / Hip-hop": { short: "Trap", note: "Dark minor loops, chords on the 808", Icon: Drum },
  "R&B / Neo-Soul": { short: "R&B", note: "9ths and 11ths, rootless keys", Icon: Heart },
  "Lo-fi / Jazz": { short: "Lo-fi", note: "maj7 and m9, ii–V–I", Icon: Coffee },
  "House / Deep": { short: "House", note: "m7 and m9 stabs on the offbeat", Icon: Speaker },
};

/** A row of choices where one is picked. */
function Chips<T extends string>({ label, value, options, onPick, glyph }: { label: string; value: T; options: [T, string][]; onPick: (value: T) => void; glyph?: (value: T) => ReactNode }) {
  return (
    <div className="chords-row">
      <span className="chords-label" id={`chips-${label}`}>
        {t(label)}
      </span>
      <div className="chords-chips" role="radiogroup" aria-labelledby={`chips-${label}`}>
        {options.map(([v, name]) => (
          <button key={v} role="radio" aria-checked={value === v} className={`chords-chip ${glyph ? "has-glyph" : ""}`} onClick={() => onPick(v)}>
            {glyph?.(v)}
            {t(name)}
          </button>
        ))}
      </div>
    </div>
  );
}

function Slider({ label, value, min, max, step, readout, icon, disabled, onChange }: { label: string; value: number; min: number; max: number; step: number; readout: string; icon?: ReactNode; disabled?: boolean; onChange: (value: number) => void }) {
  return (
    <label className={`chords-dial ${disabled ? "is-disabled" : ""}`}>
      <span className="chords-dial-label">
        {icon}
        {t(label)}
        <em>{readout}</em>
      </span>
      <input
        className="chords-range"
        type="range"
        min={min}
        max={max}
        step={step}
        value={value}
        disabled={disabled}
        onChange={(e) => onChange(Number(e.target.value))}
        style={{ "--fill": `${((value - min) / (max - min)) * 100}%` } as CSSProperties}
      />
    </label>
  );
}

function ago(at: number) {
  const s = Math.max(0, Math.round((Date.now() - at) / 1000));
  if (s < 60) return t("just now");
  const m = Math.round(s / 60);
  if (m < 60) return `${m} ${t("min ago")}`;
  const h = Math.round(m / 60);
  if (h < 24) return `${h} ${t("h ago")}`;
  return new Date(at).toLocaleDateString();
}

function Recent({ items, onClear }: { items: RunRecord[]; onClear: () => void }) {
  return (
    <section className="chords-card chords-recent" aria-labelledby="chords-recent-title">
      <header className="chords-card-head">
        <History size={16} aria-hidden="true" />
        <h2 id="chords-recent-title">{t("Recent presses")}</h2>
        {items.length > 0 && (
          <button className="chords-text-button" onClick={onClear}>
            {t("Clear")}
          </button>
        )}
      </header>
      {items.length ? (
        <AnimatedList className="chords-recent-list">
          {items.map((item) => (
            <div key={item.at} className={`chords-run ${item.ok ? "is-ok" : "is-error"}`}>
              <span className="chords-run-icon" aria-hidden="true">
                {item.ok ? <Check size={14} /> : <AlertTriangle size={14} />}
              </span>
              <span className="chords-run-text">
                <strong>{item.ok ? item.pattern_name : t("Not written")}</strong>
                <small>{item.ok ? item.channel ?? "" : runMessage(item)}</small>
              </span>
              <span className="chords-run-meta">
                {ago(item.at)}
                {item.ok && item.elapsed_ms != null && <small>{(item.elapsed_ms / 1000).toFixed(1)} s</small>}
              </span>
            </div>
          ))}
        </AnimatedList>
      ) : (
        <p className="chords-empty">{t("Each press in FL Studio shows up here.")}</p>
      )}
    </section>
  );
}

export default function ChordsPage({ notify }: { notify: (message: string, error?: boolean) => void }) {
  const { options, setOptions, reset, changed } = useChordSettings();
  const link = useFlLink(options, notify);
  const { level } = useEffects();
  const [more, setMore] = useState(false);
  const style = options.style ?? "Basic";
  const spice = options.spice ?? 0;
  const locked = options.strictKey ?? true;
  const mood = options.mood ?? 0;
  const velocity = options.velocity ?? 0.78;
  const humanize = options.humanize ?? 0.2;
  const enter = (i: number) =>
    level === "full" ? { initial: { opacity: 0, y: 14 }, animate: { opacity: 1, y: 0 }, transition: { duration: 0.42, delay: 0.06 * i, ease: [0.2, 0.8, 0.2, 1] as const } } : {};

  return (
    <div className="chords-page">
      <motion.header className="chords-heading" {...enter(0)}>
        <div className="chords-heading-text">
          <h1>{t("Chords from bass")}</h1>
          <p>{t("Write a bass in FL Studio and press one key. R9 writes the chords into a new pattern, in key, on any instrument.")}</p>
        </div>
        <ChordBloom size={240} className="art-bloom chords-hero" />
      </motion.header>

      <motion.div {...enter(1)}>
        <FlConsole
          status={link.status}
          busy={link.busy}
          last={link.history[0] ?? null}
          onRun={() => void link.run()}
          onShortcut={(accelerator) => void link.setShortcut(accelerator)}
          onChordChannel={(name) => void link.setChordChannel(name)}
          onPauseShortcut={link.pauseShortcut}
          onSetup={() => void link.setup()}
          settingUp={link.settingUp}
        />
      </motion.div>

      <motion.div {...enter(2)}>
        <SongCard options={options} notify={notify} />
      </motion.div>

      <div className="chords-columns">
        <motion.section className="chords-card chords-style-card" aria-labelledby="chords-style-title" {...enter(3)}>
          <header className="chords-card-head">
            <Sparkles size={16} aria-hidden="true" />
            <h2 id="chords-style-title">{t("Chord style")}</h2>
            <AnimatePresence mode="wait">
              <motion.span
                key={link.savedAt}
                className="chords-saved"
                initial={{ opacity: 0 }}
                animate={{ opacity: link.savedAt ? 1 : 0 }}
                transition={{ duration: 0.2 }}
              >
                {link.savedAt ? t("Used on the next press") : ""}
              </motion.span>
            </AnimatePresence>
            {changed && (
              <button className="chords-text-button" onClick={reset}>
                <RotateCcw size={13} aria-hidden="true" />
                {t("Reset")}
              </button>
            )}
          </header>

          <div className="chords-styles" role="radiogroup" aria-label={t("Genre")}>
            {[...STYLE_NAMES].sort((a, b) => Number(b === "Basic") - Number(a === "Basic")).map((name) => {
              const { short, note, Icon } = STYLE_INFO[name];
              const on = style === name;
              return (
                <button key={name} role="radio" aria-checked={on} className="chords-style" onClick={() => setOptions({ style: name, voicing: null, variation: 0 })} title={`${name}: ${t(note)}`}>
                  {on && level !== "off" && <motion.span layoutId="chords-style-on" className="chords-style-on" transition={{ type: "spring", stiffness: 420, damping: 34 }} />}
                  <Icon size={20} aria-hidden="true" />
                  <strong>{short}</strong>
                  <small>{t(note)}</small>
                </button>
              );
            })}
          </div>

          <div className="chords-dials">
            <Slider
              label="Mood"
              icon={mood < 0 ? <Moon size={15} aria-hidden="true" /> : <Sun size={15} aria-hidden="true" />}
              value={mood}
              min={-1}
              max={1}
              step={0.1}
              readout={mood < -0.2 ? t("Darker") : mood > 0.2 ? t("Brighter") : t("Neutral")}
              onChange={(v) => setOptions({ mood: v, variation: 0 })}
            />
            <Slider
              label="Spice"
              icon={<Flame size={15} aria-hidden="true" />}
              value={spice}
              min={0}
              max={1}
              step={0.05}
              disabled={locked}
              readout={locked ? t("Locked to key") : spice < 0.3 ? t("In key") : spice < 0.65 ? t("Borrowed and secondary chords") : t("Jazz substitutes")}
              onChange={(v) => setOptions({ spice: v, variation: 0 })}
            />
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

          <Chips label="Rhythm" value={options.rhythm ?? "Sam Cha"} options={[...RHYTHMS].sort((a, b) => Number(b === "Sam Cha") - Number(a === "Sam Cha")).map((r) => [r, r] as [string, string])} onPick={(rhythm) => setOptions({ rhythm })} glyph={(r) => <RhythmGlyph rhythm={r} />} />
          <Chips label="Chord change" value={options.change ?? "auto"} options={CHANGES} onPick={(change) => setOptions({ change })} glyph={(c) => <ChangeGlyph change={c} />} />

          <button className="chords-more-toggle" aria-expanded={more} onClick={() => setMore((m) => !m)}>
            {t("More settings")}
            <ChevronDown size={15} aria-hidden="true" />
          </button>
          <AnimatePresence initial={false}>
            {more && (
              <motion.div
                className="chords-more-grid"
                initial={level === "off" ? false : { opacity: 0, y: -6 }}
                animate={{ opacity: 1, y: 0 }}
                exit={level === "off" ? undefined : { opacity: 0, y: -6, transition: { duration: 0.14 } }}
                transition={{ duration: 0.22, ease: [0.2, 0.8, 0.2, 1] }}
              >
                <Chips label="Extensions" value={options.extensions ?? "auto"} options={EXTENSIONS} onPick={(extensions) => setOptions({ extensions })} />
                <Chips
                  label="Notes per chord"
                  value={String(options.voices ?? 4)}
                  options={["3", "4", "5", "6"].map((n) => [n, n] as [string, string])}
                  onPick={(n) => setOptions({ voices: Number(n) })}
                />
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
                <Slider label="Register" value={options.register ?? 67} min={52} max={80} step={1} readout={String(options.register ?? 67)} onChange={(v) => setOptions({ register: v })} />
                <Slider label="Velocity" value={velocity} min={0.2} max={1} step={0.02} readout={String(Math.round(velocity * 127))} onChange={(v) => setOptions({ velocity: v })} />
                <Slider
                  label="Human feel"
                  value={humanize}
                  min={0}
                  max={1}
                  step={0.05}
                  readout={humanize < 0.05 ? t("Exact") : humanize < 0.4 ? t("A little loose") : t("Loose")}
                  onChange={(v) => setOptions({ humanize: v })}
                />
              </motion.div>
            )}
          </AnimatePresence>
        </motion.section>

        <motion.div className="chords-side" {...enter(4)}>
          <PreviewCard options={options} setOptions={setOptions} />
          <Recent items={link.history} onClear={link.clearHistory} />
        </motion.div>
      </div>
    </div>
  );
}
