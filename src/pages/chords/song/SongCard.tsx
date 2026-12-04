import { useEffect, useMemo, useRef, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { AnimatePresence, motion } from "motion/react";
import { AudioLines, Download, FileAudio, Pause, Play, RefreshCw, Send, Trash2, X } from "lucide-react";
import { t } from "../../../lib/i18n";
import { Options, runFromChords, type OptionInput } from "../../../lib/chords/engine";
import { pcName } from "../../../lib/chords/theory";
import { GlassSwitch } from "../../../components/glassyui/glass-switch";
import { ChordRoll } from "../ChordRoll";
import { useEffects } from "../../../motion/EffectsProvider";
import { ChordKeys } from "./ChordKeys";
import { SongProgress } from "./SongProgress";
import {
  chartKey,
  chordAt,
  chordName,
  chordsForFl,
  hasPlayed,
  notesForFl,
  type FlNote,
  chordsInKey,
  degreeOf,
  EDIT_QUALITIES,
  flTempo,
  keyInfo,
  timeline,
  toBars,
  unsure,
  withChord,
  withGuess,
  type Bar,
  type Chart,
  type Guess,
  type SongKey,
} from "./songChart";
import { useSongChords, type OpenProject } from "./useSongChords";
import "./song.css";

const AUDIO = /\.(wav|mp3|flac|aiff?|m4a|ogg|aac|wv)$/i;
const PREVIEW_BARS = 8;
const PPQ = 96;

const clock = (seconds: number) => {
  const s = Math.max(0, Math.floor(seconds));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
};

/** Chords from a song: listen with the local AI, check and fix the chart,
 *  put chords and bass into FL Studio. */
export function SongCard({ options, notify }: { options: OptionInput; notify: (message: string, error?: boolean) => void }) {
  const song = useSongChords(notify);
  const [dropping, setDropping] = useState(false);
  const installed = !!song.status?.installed;

  // Native file drop gives real paths.
  useEffect(() => {
    if (!isTauri() || !installed) return;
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
            const file = payload.paths.find((p) => AUDIO.test(p));
            if (file) void song.start(file);
            else if (payload.paths.length) notify(t("Choose an audio file (WAV, MP3, FLAC, AIFF, M4A, OGG)"), true);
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
  }, [installed, notify]);

  return (
    <section className={`chords-card song-card ${dropping ? "is-dropping" : ""}`} aria-labelledby="song-card-title">
      <header className="chords-card-head">
        <AudioLines size={16} aria-hidden="true" />
        <h2 id="song-card-title">{t("Chords from a song")}</h2>
      </header>
      {!song.status ? null : !song.status.supported ? (
        <p className="chords-empty">{t("Chords from a song works on Mac and 64-bit Windows.")}</p>
      ) : !installed ? (
        <Install song={song} />
      ) : song.job ? (
        <SongProgress job={song.job} onCancel={song.cancel} />
      ) : song.chart ? (
        <ChartView key={song.chart.file} chart={song.chart} options={options} song={song} />
      ) : (
        <Start song={song} dropping={dropping} />
      )}
    </section>
  );
}

type Song = ReturnType<typeof useSongChords>;

function Install({ song }: { song: Song }) {
  const parts = Object.values(song.transfers);
  const received = parts.reduce((sum, p) => sum + (p.received ?? 0), 0);
  const total = parts.reduce((sum, p) => sum + (p.total ?? 0), 0);
  const percent = total ? Math.round((received / total) * 100) : 0;
  return (
    <div className="song-install" aria-live="polite">
      <p>{t("R9 listens to a song on this computer and writes down its chords and beat. A one-time download adds the chord AI; songs are never uploaded.")}</p>
      {song.installing ? (
        <div className="song-meter" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent}>
          <span style={{ transform: `scaleX(${percent / 100})` }} />
          <small>{total ? `${t("Downloading")} ${percent}%` : t("Connecting…")}</small>
        </div>
      ) : (
        <button className="button primary" onClick={() => void song.install()}>
          <Download size={16} />
          {t("Download chord AI")}
        </button>
      )}
    </div>
  );
}


/** Why there is nothing to pick, by what FL said. */
function openProjectNote(open: OpenProject): string {
  switch (open.status) {
    case "closed":
      return t("FL Studio is not open.");
    case "connecting":
      return t("Connecting to FL Studio…");
    case "restart":
      return t("R9 updated its link with FL Studio. Close FL Studio and open it again once.");
    default:
      return t("No song in this project yet. Drop a song in FL's playlist and it shows here.");
  }
}

/** The songs in the project open in FL Studio, as FL says, live. */
function FlProjectSongs({ open, onPick, onRefresh }: { open: OpenProject | undefined; onPick: (path: string) => void; onRefresh: () => void }) {
  const project = open?.status === "open" ? open.project : null;
  const live = open?.status === "open";
  return (
    <section className="song-projects" aria-labelledby="song-projects-title" aria-live="polite">
      <div className="song-projects-head">
        <h3 id="song-projects-title">
          <span className={`song-live ${live ? "is-on" : ""}`} aria-hidden="true" />
          {t("Songs in the project open in FL")}
        </h3>
        <button className="icon-button" aria-label={t("Look again")} onClick={onRefresh}>
          <RefreshCw size={14} />
        </button>
      </div>
      {open === undefined ? (
        <p className="song-projects-note">{t("Asking FL Studio…")}</p>
      ) : !project || project.songs.length === 0 ? (
        <p className="song-projects-note">
          {openProjectNote(open)}
        </p>
      ) : (
        <div className="song-project">
          <div className="song-project-name">
            <strong title={project.file}>{project.name}</strong>
            <small>{t("open in FL now")}</small>
          </div>
          <ul>
            {project.songs.map((s) => (
              <li key={s.path}>
                <button className="song-project-song" onClick={() => onPick(s.path)} title={s.path}>
                  <AudioLines size={15} aria-hidden="true" />
                  <span>{s.name}</span>
                  <small>{clock(s.seconds)}</small>
                  <em>{t("Find chords")}</em>
                </button>
              </li>
            ))}
          </ul>
        </div>
      )}
    </section>
  );
}

function Start({ song, dropping }: { song: Song; dropping: boolean }) {
  return (
    <div className="song-start">
      <FlProjectSongs open={song.project} onPick={(path) => void song.start(path)} onRefresh={() => void song.refreshProject()} />
      <button className={`song-drop ${dropping ? "is-over" : ""}`} onClick={() => void song.pickAndStart()}>
        <FileAudio size={18} aria-hidden="true" />
        <span>
          <strong>{dropping ? t("Drop to listen") : t("Another song")}</strong>
          <small>{t("Choose an audio file or drop one here. A 4-minute song takes about half a minute.")}</small>
        </span>
      </button>
      {song.history.length > 0 && (
        <section className="song-history-box" aria-labelledby="song-history-title">
          <h3 id="song-history-title">{t("Songs you listened to")}</h3>
          <ul className="song-history">
            {song.history.slice(0, 6).map((item) => (
              <li key={item.file}>
                <button className="song-history-open" onClick={() => void song.open(item.file)}>
                  <strong>{item.title}</strong>
                  <small>
                    {Math.round(item.bpm * 10) / 10} BPM, {clock(item.duration)}
                  </small>
                </button>
                <button className="icon-button" aria-label={`${t("Delete")} ${item.title}`} onClick={() => void song.remove(item.file)}>
                  <Trash2 size={14} />
                </button>
              </li>
            ))}
          </ul>
        </section>
      )}
      <small className="song-credit">{t("Chord AI: Music X Lab (ISMIR 2019) and Beat This! (JKU Linz), MIT licence. Runs on this computer.")}</small>
    </div>
  );
}

/** The colour class of a chord: its degree in the key, or outside it. */
function tone(chord: { root: number | null; quality: string | null }, key: SongKey | null): string {
  if (chord.root == null) return "tone-none";
  const { degree } = degreeOf(chord, key);
  return degree ? `tone-${degree}` : "tone-out";
}

const KEYS_TO_PICK = Array.from({ length: 24 }, (_, i) => keyInfo(i % 12, i >= 12));

/** The song's key, large: change it to hold the chords to another key. Its
 *  scale, the tempo, and the chords the AI wants checked. */
function KeyBar({ chart, songKey, toCheck, rekeying, onRekey, onCheck }: { chart: Chart; songKey: SongKey | null; toCheck: number; rekeying: boolean; onRekey: (tonic: number, minor: boolean) => void; onCheck: () => void }) {
  const { level } = useEffects();
  const grid = chart.transcript.grid;
  const tempo = flTempo(chart.transcript);
  const value = songKey ? `${songKey.tonic}:${songKey.mode === "minor" ? 1 : 0}` : "";
  return (
    <div className="song-keybar">
      <div className="song-key">
        <span className="song-key-label">{t("Key")}</span>
        <label className="song-key-pick">
          <AnimatePresence mode="wait" initial={false}>
            <motion.span
              key={songKey?.name ?? "none"}
              className="song-key-name"
              aria-hidden="true"
              initial={level === "off" ? false : { opacity: 0, y: level === "full" ? 10 : 0 }}
              animate={{ opacity: 1, y: 0 }}
              exit={level === "off" ? undefined : { opacity: 0, y: level === "full" ? -10 : 0 }}
              transition={{ duration: level === "full" ? 0.22 : 0.1 }}
            >
              {songKey?.name ?? "–"}
            </motion.span>
          </AnimatePresence>
          <select
            aria-label={t("Hold the chords to another key")}
            value={value}
            disabled={rekeying}
            onChange={(e) => {
              const [tonic, minor] = e.target.value.split(":").map(Number);
              onRekey(tonic, minor === 1);
            }}
          >
            {KEYS_TO_PICK.map((k) => (
              <option key={`${k.tonic}:${k.mode}`} value={`${k.tonic}:${k.mode === "minor" ? 1 : 0}`}>
                {k.name}
              </option>
            ))}
          </select>
        </label>
        {songKey && (
          <ol className="song-scale-notes" aria-label={`${t("Scale")} ${songKey.name}`}>
            {songKey.notes.map((n, i) => (
              <li key={n} className={`tone-${i + 1} ${i === 0 ? "is-tonic" : ""}`}>
                {n}
              </li>
            ))}
          </ol>
        )}
      </div>
      <div className="song-tempo">
        <span className="song-key-label">{t("Tempo")}</span>
        <strong>
          {tempo}
          <small>BPM</small>
        </strong>
        <span className={`song-tempo-note ${grid && !grid.steady ? "is-moving" : ""}`}>
          {grid && !grid.steady ? t("The tempo moves in this song; FL's notes follow it on average.") : `${grid?.perBar ?? 4}/4, ${t("steady")}`}
        </span>
      </div>
      <div className="song-check">
        {toCheck > 0 ? (
          <button className="song-check-button" onClick={onCheck}>
            <span className="song-check-count">{toCheck}</span>
            <span>{toCheck === 1 ? t("chord to check") : t("chords to check")}</span>
          </button>
        ) : (
          <span className="song-check-done">{t("All chords sure")}</span>
        )}
      </div>
    </div>
  );
}

function ChartView({ chart, options, song }: { chart: Chart; options: OptionInput; song: Song }) {
  const { level } = useEffects();
  const key = useMemo(() => chartKey(chart.transcript), [chart.transcript]);
  const flats = key?.flats ?? false;
  const time = useMemo(() => timeline(chart.transcript), [chart.transcript]);
  const toCheck = useMemo(() => chart.transcript.chords.map((c, i) => (unsure(c) ? i : -1)).filter((i) => i >= 0), [chart.transcript.chords]);
  const inKey = useMemo(() => (key ? chordsInKey(key) : []), [key]);
  const bars = useMemo(() => toBars(chart.transcript, flats), [chart.transcript, flats]);
  const [from, setFrom] = useState(0);
  const [to, setTo] = useState(Math.max(0, bars.length - 1));
  const [editing, setEditing] = useState<number | null>(null);
  const [withBass, setWithBass] = useState(true);
  const [withTempo, setWithTempo] = useState(true);
  const songNotes = hasPlayed(chart.transcript);
  const [useSongNotes, setUseSongNotes] = useState(true);
  const real = songNotes && useSongNotes;
  const position = song.player?.position ?? -1;
  const playing = !!song.player?.playing;
  const current = playing || position > 0 ? bars.findIndex((b) => position >= b.start && position < b.end) : -1;

  const list = useRef<HTMLOListElement>(null);
  // Keep the playing bar in view, inside the chart only (the page stays put).
  useEffect(() => {
    const box = list.current;
    const cell = box?.children[current] as HTMLElement | undefined;
    if (!box || !cell || !playing) return;
    if (cell.offsetTop < box.scrollTop || cell.offsetTop + cell.offsetHeight > box.scrollTop + box.clientHeight)
      box.scrollTop = cell.offsetTop - box.clientHeight / 3;
  }, [current, playing]);

  const forFl = useMemo(() => chordsForFl(chart.transcript, bars, from, to), [chart.transcript, bars, from, to]);
  const played = useMemo(
    () =>
      real
        ? { notes: notesForFl(chart.transcript, bars, from, to, "keys"), bass_notes: withBass ? notesForFl(chart.transcript, bars, from, to, "bass") : [] }
        : null,
    [real, chart.transcript, bars, from, to, withBass],
  );
  const preview = useMemo(() => {
    const limit = PREVIEW_BARS * 4;
    const ticks = forFl.filter(([s]) => s < limit).map(([s, e, r, q, b]) => [s * PPQ, Math.min(e, limit) * PPQ, r, q, b] as typeof forFl[number]);
    const voiced = runFromChords(ticks, PPQ, 4, 4, new Options(options));
    if (!played) return voiced;
    // The song's own notes, under the chord names.
    const inView = (n: FlNote) => n[0] < limit;
    return {
      ...voiced,
      events: played.notes.filter(inView).map(([s, l, pitch, velocity], hit) => ({
        pitch,
        time: s * PPQ,
        length: Math.min(l, limit - s) * PPQ,
        velocity,
        hit,
      })),
      bass: played.bass_notes.filter(inView).map(([s, l, pitch]) => [pitch, s * PPQ, Math.min(l, limit - s) * PPQ] as [number, number, number]),
    };
  }, [forFl, options, played]);

  const edited = editing == null ? null : chart.transcript.chords[editing];
  const playingChord = position >= 0 ? chordAt(chart.transcript.chords, position) : null;
  const firstInRange = bars[from]?.chords[0]?.index ?? null;
  const shown = editing ?? (playing ? playingChord : null) ?? playingChord ?? firstInRange;
  const setChord = (root: number | null, quality: string | null) => {
    if (editing == null) return;
    void song.save(withChord(chart.transcript.chords, editing, root, quality));
  };
  const setGuess = (guess: Guess) => {
    if (editing == null) return;
    void song.save(withGuess(chart.transcript.chords, editing, guess));
  };
  /** Open the next chord to check after the one being edited, in view. */
  const checkNext = () => {
    const next = toCheck.find((i) => i > (editing ?? -1)) ?? toCheck[0];
    if (next == null) return setEditing(null);
    setEditing(next);
    const barIndex = bars.findIndex((b) => b.chords.some((c) => c.index === next));
    const box = list.current;
    const cell = box?.children[barIndex] as HTMLElement | undefined;
    if (box && cell) box.scrollTop = cell.offsetTop - box.clientHeight / 3;
  };
  const sameChord = (a: Guess, b: Guess) => a.root === b.root && a.quality === b.quality && (a.bass ?? null) === (b.bass ?? null);

  return (
    <div className="song-chart">
      <KeyBar chart={chart} songKey={key} toCheck={toCheck.length} rekeying={song.rekeying} onRekey={(tonic, minor) => void song.rekey(tonic, minor)} onCheck={checkNext} />
      <div className="song-title-row">
        <button className="chords-play" onClick={() => void (playing ? song.pause() : song.play())} aria-label={playing ? t("Pause") : t("Play the song")}>
          {playing ? <Pause size={18} fill="currentColor" /> : <Play size={20} fill="currentColor" />}
        </button>
        <div className="song-title">
          <strong title={chart.source}>{chart.title}</strong>
          <small>
            {position >= 0 ? clock(position) : "0:00"} / {clock(chart.transcript.duration)}
            {chart.edited ? ` · ${t("edited")}` : ""}
          </small>
        </div>
        <button className="icon-button" aria-label={t("Close the chart")} onClick={() => { void song.pause(); song.close(); }}>
          <X size={16} />
        </button>
      </div>

      <ol ref={list} className="song-bars" aria-label={t("Chord chart")}>
        {bars.map((bar, i) => (
          <BarCell
            key={bar.number}
            index={i}
            songKey={key}
            motionLevel={level}
            bar={bar}
            current={i === current}
            outside={i < from || i > to}
            editing={editing}
            chords={chart.transcript.chords}
            onEdit={setEditing}
            onPlay={() => void song.play(bar.start)}
          />
        ))}
      </ol>

      <AnimatePresence initial={false}>
        {edited && editing != null && (
          <motion.div
            key="editor"
            className="song-editor"
            role="group"
            aria-label={t("Change chord")}
            initial={level === "off" ? false : { opacity: 0, y: -6 }}
            animate={{ opacity: 1, y: 0, transition: { duration: level === "full" ? 0.2 : 0.01 } }}
            exit={level === "off" ? undefined : { opacity: 0, y: -4, transition: { duration: 0.12 } }}
          >
            <div className="song-editor-head">
              <strong>{chordName(edited, flats)}</strong>
              <small>
                {t("Bar")} {(bars.find((b) => b.chords.some((c) => c.index === editing))?.number ?? "")}, {clock(edited.start)}–{clock(edited.end)}
              </small>
              <button className="chords-text-button" onClick={() => void song.play(edited.start)}>
                {t("Listen")}
              </button>
              {toCheck.length > 0 && (
                <button className="chords-text-button" onClick={checkNext}>
                  {t("Next to check")}
                </button>
              )}
              <button className="chords-text-button" onClick={() => setEditing(null)}>
                {t("Done")}
              </button>
            </div>
            {unsure(edited) && (
              <p className="song-editor-why">
                {edited.heard
                  ? `${t("Not sure here: the AI also hears")} ${chordName(edited.heard, flats)}${key ? ` (${t("outside")} ${key.name})` : ""}.`
                  : t("Not sure here: the AI hears a mix of chords. Listen and pick the one that fits.")}
              </p>
            )}
            <div className="song-suggest" role="radiogroup" aria-label={t("Likeliest chords")}>
              {[{ label: edited.label, root: edited.root, quality: edited.quality, bass: edited.bass }, ...(edited.options ?? []), ...(edited.heard ? [edited.heard] : [])]
                .filter((g, i, all) => all.findIndex((o) => sameChord(o, g)) === i)
                .map((g, i) => {
                  const outside = edited.heard != null && sameChord(g, edited.heard);
                  return (
                    <button key={g.label + i} role="radio" aria-checked={sameChord(g, edited)} className={`song-suggest-chord ${tone(g, key)} ${outside ? "is-outside" : ""}`} onClick={() => setGuess(g)}>
                      <strong>
                        {chordName(g, flats)} <em>{degreeOf(g, key).numeral}</em>
                      </strong>
                      <small>{i === 0 ? t("now") : outside ? t("AI heard, out of key") : t("in the key")}</small>
                    </button>
                  );
                })}
            </div>
            {inKey.length > 0 && (
              <div className="chords-chips" role="radiogroup" aria-label={key ? `${t("Chords in")} ${key.name}` : t("Chords in the key")}>
                {inKey.map((g) => (
                  <button key={g.label} role="radio" aria-checked={sameChord(g, edited)} className={`chords-chip song-key-chip ${tone(g, key)}`} onClick={() => setGuess(g)}>
                    {chordName(g, flats)}
                  </button>
                ))}
              </div>
            )}
            <details className="song-editor-more">
              <summary>{t("Any chord")}</summary>
              <div className="chords-chips" role="radiogroup" aria-label={t("Root")}>
                {Array.from({ length: 12 }, (_, pc) => (
                  <button key={pc} role="radio" aria-checked={edited.root === pc} className="chords-chip" onClick={() => setChord(pc, edited.quality ?? "maj")}>
                    {pcName(pc, flats)}
                  </button>
                ))}
                <button role="radio" aria-checked={edited.root == null} className="chords-chip" onClick={() => setChord(null, null)}>
                  N.C.
                </button>
              </div>
              {edited.root != null && (
                <div className="chords-chips" role="radiogroup" aria-label={t("Chord type")}>
                  {EDIT_QUALITIES.map((q) => (
                    <button key={q} role="radio" aria-checked={edited.quality === q && edited.bass == null} className="chords-chip" onClick={() => setChord(edited.root, q)}>
                      {chordName({ root: edited.root, quality: q, bass: null }, flats)}
                    </button>
                  ))}
                </div>
              )}
            </details>
          </motion.div>
        )}
      </AnimatePresence>

      <div className={`song-picture ${shown == null ? "" : tone(chart.transcript.chords[shown], key)}`}>
        <ChordKeys
          span={shown == null ? null : chart.transcript.chords[shown]}
          songKey={key}
          flats={flats}
          caption={editing != null ? t("Chord you picked") : playing ? t("Playing now") : t("Click a chord to see it")}
        />
      </div>

      <div className="song-fl">
        <div className="song-range">
          <label className="chords-field">
            <span className="chords-label">{t("From bar")}</span>
            <select className="chords-input" value={from} onChange={(e) => { const v = Number(e.target.value); setFrom(v); if (v > to) setTo(v); }}>
              {bars.map((b, i) => (
                <option key={b.number} value={i}>{b.number}</option>
              ))}
            </select>
          </label>
          <label className="chords-field">
            <span className="chords-label">{t("To bar")}</span>
            <select className="chords-input" value={to} onChange={(e) => { const v = Number(e.target.value); setTo(v); if (v < from) setFrom(v); }}>
              {bars.map((b, i) => (
                <option key={b.number} value={i}>{b.number}</option>
              ))}
            </select>
          </label>
          {songNotes && (
            <label className="song-toggle">
              <span>{t("The song's own notes")}</span>
              <GlassSwitch checked={useSongNotes} onCheckedChange={setUseSongNotes} aria-label={t("The song's own notes")} />
            </label>
          )}
          <label className="song-toggle">
            <span>{t("Bass pattern too")}</span>
            <GlassSwitch checked={withBass} onCheckedChange={setWithBass} aria-label={t("Bass pattern too")} />
          </label>
          <label className="song-toggle">
            <span>
              {t("Set FL's tempo")} ({flTempo(chart.transcript)})
            </span>
            <GlassSwitch checked={withTempo} onCheckedChange={setWithTempo} aria-label={t("Set FL's tempo")} />
          </label>
        </div>
        <ChordRoll result={preview} progress={-1} />
        <div className="song-send">
          <small>
            {from === 0
              ? t("Place the pattern where the song's audio clip starts: the chords line up with it.")
              : `${t("The pattern starts at the song's bar")} ${bars[from]?.number ?? ""}.`}{" "}
            {real
              ? t("FL gets the notes the song plays (its instruments and bass line), not chords voiced by the app.")
              : t("Uses your chord style below: voicing, rhythm and register.")}
            {!time.steady ? ` ${t("The tempo moves in this song; FL's notes follow it on average.")}` : ""}
          </small>
          <button
            className="button primary"
            disabled={song.sending || (!forFl.length && !played?.notes.length)}
            onClick={() => void song.putInFl(forFl, withBass, withTempo ? flTempo(chart.transcript) : null, played)}
          >
            <Send size={15} />
            {song.sending ? t("Putting in FL…") : t("Put in FL")}
          </button>
        </div>
      </div>
    </div>
  );
}

function BarCell({
  bar,
  index,
  songKey,
  motionLevel,
  current,
  outside,
  editing,
  chords,
  onEdit,
  onPlay,
}: {
  bar: Bar;
  index: number;
  songKey: SongKey | null;
  motionLevel: string;
  current: boolean;
  outside: boolean;
  editing: number | null;
  chords: Chart["transcript"]["chords"];
  onEdit: (index: number) => void;
  onPlay: () => void;
}) {
  const full = motionLevel === "full";
  return (
    <motion.li
      className={`song-bar ${current ? "is-current" : ""} ${outside ? "is-outside" : ""}`}
      initial={full ? { opacity: 0, y: 8 } : false}
      animate={{ opacity: 1, y: 0 }}
      transition={full ? { duration: 0.32, delay: Math.min(index, 24) * 0.018, ease: [0.2, 0.8, 0.2, 1] } : { duration: 0 }}
    >
      {current && motionLevel !== "off" && (
        <motion.span layoutId="song-playhead" className="song-playhead" aria-hidden="true" transition={{ type: "spring", stiffness: 500, damping: 40 }} />
      )}
      <button className="song-bar-number" onClick={onPlay} aria-label={`${t("Play from bar")} ${bar.number}`}>
        {bar.number}
      </button>
      <div className="song-bar-chords">
        {bar.chords.length === 0 ? (
          <span className="song-bar-empty" aria-hidden="true">
            ·
          </span>
        ) : (
          bar.chords.map((c) => {
            const span = chords[c.index];
            const check = unsure(span);
            const { numeral } = degreeOf(span, songKey);
            return (
              <button
                key={c.index}
                className={`song-chord ${tone(span, songKey)} ${c.carried ? "is-carried" : ""} ${check ? "is-unsure" : ""} ${editing === c.index ? "is-editing" : ""}`}
                onClick={() => onEdit(c.index)}
                aria-label={`${t("Change chord")} ${c.name}${check ? `, ${t("check this chord")}` : ""}`}
              >
                <AnimatePresence mode="popLayout" initial={false}>
                  <motion.span
                    key={c.name}
                    className="song-chord-name"
                    initial={full ? { opacity: 0, scale: 0.7 } : false}
                    animate={{ opacity: 1, scale: 1 }}
                    exit={full ? { opacity: 0, scale: 0.7 } : undefined}
                    transition={{ type: "spring", stiffness: 520, damping: 30 }}
                  >
                    {c.name}
                  </motion.span>
                </AnimatePresence>
                {numeral && <small className="song-chord-numeral">{numeral}</small>}
              </button>
            );
          })
        )}
      </div>
    </motion.li>
  );
}
