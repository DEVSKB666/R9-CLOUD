import { useEffect, useMemo, useRef, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { AudioLines, Download, FileAudio, Pause, Play, Send, Trash2, X } from "lucide-react";
import { t } from "../../../lib/i18n";
import { Options, runFromChords, type OptionInput } from "../../../lib/chords/engine";
import { pcName } from "../../../lib/chords/theory";
import { GlassSwitch } from "../../../components/glassyui/glass-switch";
import { ChordRoll } from "../ChordRoll";
import { ChordKeys } from "./ChordKeys";
import { chordAt, chordName, chordsForFl, EDIT_QUALITIES, songKey, toBars, withChord, type Bar, type Chart } from "./songChart";
import { songJobFraction, useSongChords, type SongJob } from "./useSongChords";
import "./song.css";

const AUDIO = /\.(wav|mp3|flac|aiff?|m4a|ogg|aac|wv)$/i;
const PREVIEW_BARS = 8;
const PPQ = 96;

const clock = (seconds: number) => {
  const s = Math.max(0, Math.floor(seconds));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
};

function stageText(job: SongJob): string {
  switch (job.stage) {
    case "decoding":
      return t("Opening the song…");
    case "loading":
      return t("Starting the chord AI…");
    case "chords":
      return t("Listening for chords…");
    case "beats":
      return t("Finding the beat…");
    default:
      return "";
  }
}

/** Chords from a song: listen with the local AI, check and fix the chart,
 *  put chords and bass into FL Studio. */
export function SongCard({ options, notify }: { options: OptionInput; notify: (message: string, error?: boolean) => void }) {
  const song = useSongChords(notify);
  const key = useMemo(() => (song.chart ? songKey(song.chart.transcript.chords) : null), [song.chart]);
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
        {song.chart && (
          <dl className="chords-facts">
            {key && (
              <div>
                <dt>{t("Key")}</dt>
                <dd>{key.name}</dd>
              </div>
            )}
            <div>
              <dt>{t("Tempo")}</dt>
              <dd>{Math.round(song.chart.transcript.bpm)} BPM</dd>
            </div>
            <div>
              <dt>{t("Length")}</dt>
              <dd>{clock(song.chart.transcript.duration)}</dd>
            </div>
          </dl>
        )}
      </header>
      {!song.status ? null : !song.status.supported ? (
        <p className="chords-empty">{t("Chords from a song works on Mac and 64-bit Windows.")}</p>
      ) : !installed ? (
        <Install song={song} />
      ) : song.job ? (
        <Listening job={song.job} onCancel={song.cancel} />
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

function Listening({ job, onCancel }: { job: SongJob; onCancel: () => void }) {
  const fraction = songJobFraction(job);
  return (
    <div className="song-listening" aria-live="polite">
      <strong>{job.title ?? t("Your song")}</strong>
      <div className="song-meter" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(fraction * 100)}>
        <span style={{ transform: `scaleX(${fraction})` }} />
        <small>{stageText(job)}</small>
      </div>
      <button className="chords-text-button" onClick={onCancel}>
        {t("Cancel")}
      </button>
    </div>
  );
}

function Start({ song, dropping }: { song: Song; dropping: boolean }) {
  return (
    <div className="song-start">
      <button className={`song-drop ${dropping ? "is-over" : ""}`} onClick={() => void song.pickAndStart()}>
        <FileAudio size={22} aria-hidden="true" />
        <strong>{dropping ? t("Drop to listen") : t("Choose a song")}</strong>
        <small>{t("or drop an audio file here. A 4-minute song takes about half a minute.")}</small>
      </button>
      <small className="song-credit">{t("Chord AI: Music X Lab (ISMIR 2019) and Beat This! (JKU Linz), MIT licence. Runs on this computer.")}</small>
      {song.history.length > 0 && (
        <ul className="song-history" aria-label={t("Songs you listened to")}>
          {song.history.slice(0, 6).map((item) => (
            <li key={item.file}>
              <button className="song-history-open" onClick={() => void song.open(item.file)}>
                <strong>{item.title}</strong>
                <small>
                  {Math.round(item.bpm)} BPM · {clock(item.duration)}
                </small>
              </button>
              <button className="icon-button" aria-label={`${t("Delete")} ${item.title}`} onClick={() => void song.remove(item.file)}>
                <Trash2 size={14} />
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

function ChartView({ chart, options, song }: { chart: Chart; options: OptionInput; song: Song }) {
  const key = useMemo(() => songKey(chart.transcript.chords), [chart.transcript.chords]);
  const flats = key?.flats ?? false;
  const bars = useMemo(() => toBars(chart.transcript, flats), [chart.transcript, flats]);
  const [from, setFrom] = useState(0);
  const [to, setTo] = useState(Math.max(0, bars.length - 1));
  const [editing, setEditing] = useState<number | null>(null);
  const [withBass, setWithBass] = useState(true);
  const [withTempo, setWithTempo] = useState(true);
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
  const preview = useMemo(() => {
    const limit = PREVIEW_BARS * 4;
    const ticks = forFl.filter(([s]) => s < limit).map(([s, e, r, q, b]) => [s * PPQ, Math.min(e, limit) * PPQ, r, q, b] as typeof forFl[number]);
    return runFromChords(ticks, PPQ, 4, 4, new Options(options));
  }, [forFl, options]);

  const edited = editing == null ? null : chart.transcript.chords[editing];
  const playingChord = position >= 0 ? chordAt(chart.transcript.chords, position) : null;
  const firstInRange = bars[from]?.chords[0]?.index ?? null;
  const shown = editing ?? (playing ? playingChord : null) ?? playingChord ?? firstInRange;
  const setChord = (root: number | null, quality: string | null) => {
    if (editing == null) return;
    void song.save(withChord(chart.transcript.chords, editing, root, quality));
  };

  return (
    <div className="song-chart">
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
            bar={bar}
            current={i === current}
            outside={i < from || i > to}
            editing={editing}
            onEdit={setEditing}
            onPlay={() => void song.play(bar.start)}
          />
        ))}
      </ol>

      {edited && editing != null && (
        <div className="song-editor" role="group" aria-label={t("Change chord")}>
          <div className="song-editor-head">
            <strong>{chordName(edited, flats)}</strong>
            <small>
              {clock(edited.start)} – {clock(edited.end)}
            </small>
            <button className="chords-text-button" onClick={() => setEditing(null)}>
              {t("Done")}
            </button>
          </div>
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
                <button key={q} role="radio" aria-checked={edited.quality === q} className="chords-chip" onClick={() => setChord(edited.root, q)}>
                  {chordName({ root: edited.root, quality: q, bass: null }, flats)}
                </button>
              ))}
            </div>
          )}
        </div>
      )}

      <div className="song-picture">
        <ChordKeys
          span={shown == null ? null : chart.transcript.chords[shown]}
          songKey={key}
          flats={flats}
          caption={editing != null ? t("Chord you picked") : playing ? t("Playing now") : t("Click a chord to see it")}
        />
        {key && (
          <div className="song-scale">
            <span className="chords-label">
              {t("Scale")} {key.name}
            </span>
            <ol>
              {key.notes.map((n, i) => (
                <li key={n} className={i === 0 ? "is-tonic" : ""}>
                  {n}
                </li>
              ))}
            </ol>
          </div>
        )}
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
          <label className="song-toggle">
            <span>{t("Bass pattern too")}</span>
            <GlassSwitch checked={withBass} onCheckedChange={setWithBass} aria-label={t("Bass pattern too")} />
          </label>
          <label className="song-toggle">
            <span>
              {t("Set FL's tempo")} ({Math.round(chart.transcript.bpm)})
            </span>
            <GlassSwitch checked={withTempo} onCheckedChange={setWithTempo} aria-label={t("Set FL's tempo")} />
          </label>
        </div>
        <ChordRoll result={preview} progress={-1} />
        <div className="song-send">
          <small>{t("Uses your chord style below: voicing, rhythm and register.")}</small>
          <button
            className="button primary"
            disabled={song.sending || !forFl.length}
            onClick={() => void song.putInFl(forFl, withBass, withTempo ? Math.round(chart.transcript.bpm * 10) / 10 : null)}
          >
            <Send size={15} />
            {song.sending ? t("Putting in FL…") : t("Put in FL")}
          </button>
        </div>
      </div>
    </div>
  );
}

function BarCell({ bar, current, outside, editing, onEdit, onPlay }: { bar: Bar; current: boolean; outside: boolean; editing: number | null; onEdit: (index: number) => void; onPlay: () => void }) {
  return (
    <li className={`song-bar ${current ? "is-current" : ""} ${outside ? "is-outside" : ""}`}>
      <button className="song-bar-number" onClick={onPlay} aria-label={`${t("Play from bar")} ${bar.number}`}>
        {bar.number}
      </button>
      <div className="song-bar-chords">
        {bar.chords.length === 0 ? (
          <span className="song-bar-empty" aria-hidden="true">
            ·
          </span>
        ) : (
          bar.chords.map((c) => (
            <button
              key={c.index}
              className={`song-chord ${c.carried ? "is-carried" : ""} ${editing === c.index ? "is-editing" : ""}`}
              onClick={() => onEdit(c.index)}
              aria-label={`${t("Change chord")} ${c.name}`}
            >
              {c.name}
            </button>
          ))
        )}
      </div>
    </li>
  );
}
