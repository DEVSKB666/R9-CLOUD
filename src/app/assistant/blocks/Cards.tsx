/**
 * The cards under an answer. Each is drawn from a real result in the
 * conversation's store, never from the model's words, and says where its
 * facts came from. Actions run only when their button is pressed.
 */
import { useEffect, useState, type ReactNode } from "react";
import { motion } from "motion/react";
import { ArrowDownToLine, ArrowRight, AudioLines, BookOpen, Calculator, Check, Disc3, ExternalLink, FileAudio, Gauge, Globe, Heart, ImageIcon, KeyRound, ListMusic, LoaderCircle, Music2, Pause, Play, Scale, Sparkles, UserRound, Wand2, X } from "lucide-react";
import { call, errorMessage } from "../../../lib/api";
import { currentLanguage, t } from "../../../lib/i18n";
import type { NoteInfo } from "../../../lib/music/note";
import type { Progression } from "../../../lib/music/progression";
import { MEASURED, siteOf, type Sure } from "../../../lib/music/songKey";
import { camelot, notePc, parseMusicKey } from "../../../lib/music/theory";
import { Options, runFromChords } from "../../../lib/chords/engine";
import { ChordRoll } from "../../../pages/chords/ChordRoll";
import { ChordPreview } from "../../../pages/chords/preview";
import type { Sample } from "../../../lib/types";
import type { Workspace } from "../../../hooks/useWorkspace";
import { useEffects } from "../../../motion/EffectsProvider";
import { tempoLabel } from "../../../pages/library/matchState";
import { actionTitle, runAction, type ActionContext } from "../actions";
import { openPicture, type Block, type Found, type Outcome } from "../chat";
import { guideTopic } from "../guide";
import { playSong, stopSong, useSongPlayer } from "../songPlayer";
import type { CalcItem, SongKeyItem, Store, WebPage } from "../skills";
import { CamelotWheel, LoudnessMeter, ProgressRing, ScaleKeys, TempoPulse } from "./Visuals";

type Song = { ref: string; title?: string; artist?: string; album?: string; cover?: string; seconds?: number; bpm?: number; released?: string; preview?: string; link?: string; genres?: string[] };
type Artist = Record<string, unknown> & { ref: string; name?: string; picture?: string; fans?: number; top?: Song[]; link?: string };

export interface CardProps {
  block: Block;
  store: Store;
  w: Workspace;
  ctx: ActionContext;
  renderSounds: (found: Found) => ReactNode;
  /** Keeps what came of a button with the conversation. */
  onOutcome: (outcome: Outcome) => void;
  i: number;
}

/** Where a card's facts came from, always shown. */
function Source({ children }: { children: ReactNode }) {
  return <p className="assist-source">{children}</p>;
}

/** A link to a public page, opened in the system browser. */
function WebLink({ href, children, className }: { href: string; children: ReactNode; className?: string }) {
  return (
    <a className={className} href={href} rel="noreferrer" onClick={(e) => {
      e.preventDefault();
      void call("music_open_link", { url: href }).catch(() => {});
    }}>
      {children}
    </a>
  );
}

/** Sounds that no search holds, shaped like one so they are listed the same way. */
const soundList = (title: string, samples: Sample[]): Found => ({ title, filters: { kind: null, genres: [], types: [], instruments: [], bpmMin: null, bpmMax: null, key: null, text: "" }, wider: false, samples, total: samples.length });

/** Each card arrives a little after the one before; at once when motion is reduced. */
function Card({ i, className, icon, title, children }: { i: number; className?: string; icon: ReactNode; title: string; children: ReactNode }) {
  const { level } = useEffects();
  const move = level === "full" ? { opacity: 0, y: 10, scale: 0.98 } : level === "off" ? false : { opacity: 0 };
  return (
    <motion.section className={`assist-card ${className ?? ""}`} aria-label={title}
      initial={move} animate={{ opacity: 1, y: 0, scale: 1 }} transition={{ duration: 0.28, delay: level === "off" ? 0 : i * 0.045, ease: [0.2, 0.8, 0.2, 1] }}>
      <header className="assist-card-head">
        <span className="assist-card-icon" aria-hidden="true">{icon}</span>
        <h3>{title}</h3>
      </header>
      {children}
    </motion.section>
  );
}

const minutes = (s?: number) => (s ? `${Math.floor(s / 60)}:${String(Math.round(s % 60)).padStart(2, "0")}` : "");

/** A cover from Deezer, in a fixed square so nothing moves while it loads; a shape when there is none. */
function Cover({ src, alt, round }: { src?: string; alt: string; round?: boolean }) {
  const [broken, setBroken] = useState(false);
  return (
    <span className={`assist-cover ${round ? "is-round" : ""}`}>
      {src && !broken ? <img src={src} alt={alt} loading="lazy" decoding="async" onError={() => setBroken(true)} draggable={false} /> : <Disc3 aria-hidden="true" />}
    </span>
  );
}

/** Play a song's preview in the song player, with a ring while it plays. */
function PreviewButton({ song }: { song: Pick<Song, "ref" | "title" | "preview"> }) {
  const player = useSongPlayer();
  if (!song.preview) return null;
  const status = player.song === song.ref ? player.status : "idle";
  return (
    <button type="button" className="assist-preview" onClick={() => void (status === "idle" ? playSong(song.ref).catch(() => {}) : stopSong())} aria-label={`${t(status === "playing" ? "Pause" : "Play preview")}: ${song.title}`}>
      <ProgressRing value={status === "playing" ? player.progress : 0} />
      <span>{status === "loading" ? <LoaderCircle size={16} className="spin" /> : status === "playing" ? <Pause size={16} fill="currentColor" /> : <Play size={16} fill="currentColor" />}</span>
    </button>
  );
}

function SongCard({ song, i, analysis }: { song: Song; i: number; analysis?: Record<string, unknown> }) {
  const facts: [string, string][] = [];
  if (song.bpm) facts.push(["BPM", `${song.bpm}`]);
  else if (typeof analysis?.bpm === "number") facts.push(["BPM", `${analysis.bpm}*`]);
  if (typeof analysis?.key === "string") facts.push([t("Key"), `${analysis.key}*${analysis.camelot ? ` · ${analysis.camelot}` : ""}`]);
  if (song.seconds) facts.push([t("Length"), minutes(song.seconds)]);
  if (song.released) facts.push([t("Released"), song.released]);
  return (
    <Card i={i} className="assist-song" icon={<Music2 size={15} />} title={t("Song")}>
      <div className="assist-song-row">
        <Cover src={song.cover} alt={`${song.album ?? song.title} cover`} />
        <div className="assist-song-text">
          <strong title={song.title}>{song.title}</strong>
          <span>{song.artist}{song.album ? ` · ${song.album}` : ""}</span>
          {song.genres?.length ? <small>{song.genres.join(", ")}</small> : null}
        </div>
        <PreviewButton song={song} />
      </div>
      {facts.length > 0 && (
        <dl className="assist-facts">
          {facts.map(([k, v]) => <div key={k}><dt>{k}</dt><dd>{v}</dd></div>)}
        </dl>
      )}
      <Source>
        Deezer{analysis ? ` · * ${t("measured from the 30-second preview on this computer")}` : ""}
        {song.link && <WebLink href={song.link}>{t("Open on Deezer")}<ExternalLink size={11} /></WebLink>}
      </Source>
    </Card>
  );
}

function SongList({ songs, i, title }: { songs: Song[]; i: number; title: string }) {
  return (
    <Card i={i} className="assist-songs" icon={<ListMusic size={15} />} title={title}>
      <ol>
        {songs.slice(0, 8).map((s) => (
          <li key={s.ref}>
            <Cover src={s.cover} alt="" />
            <span className="assist-song-text"><strong title={s.title}>{s.title}</strong><span>{s.artist}</span></span>
            <PreviewButton song={s} />
          </li>
        ))}
      </ol>
      <Source>Deezer</Source>
    </Card>
  );
}

function ArtistCard({ artist, i }: { artist: Artist; i: number }) {
  return (
    <Card i={i} className="assist-artist" icon={<UserRound size={15} />} title={t("Artist")}>
      <div className="assist-artist-row">
        <Cover src={artist.picture} alt={artist.name ?? ""} round />
        <div className="assist-song-text">
          <strong>{artist.name}</strong>
          {artist.fans ? <span>{Number(artist.fans).toLocaleString()} {t("fans on Deezer")}</span> : null}
        </div>
      </div>
      {artist.top?.length ? (
        <ol className="assist-top">
          {artist.top.map((s) => <li key={s.ref}><span>{s.title}</span><PreviewButton song={s} /></li>)}
        </ol>
      ) : null}
      <Source>Deezer{artist.link && <WebLink href={artist.link}>{t("Open on Deezer")}<ExternalLink size={11} /></WebLink>}</Source>
    </Card>
  );
}

function KeyCard({ data, i }: { data: Record<string, unknown>; i: number }) {
  const key = parseMusicKey(String(data.key));
  const at = key ? camelot(key) : null;
  const mixes = (data.mixesWith as { key: string; camelot: string }[] | undefined) ?? [];
  const scale = (data.scale as string[] | undefined) ?? [];
  return (
    <Card i={i} className="assist-key" icon={<KeyRound size={15} />} title={String(data.key)}>
      <div className="assist-key-grid">
        {at && <CamelotWheel at={at} mixes={mixes.map((m) => m.camelot)} />}
        <div className="assist-key-facts">
          {key && <ScaleKeys pcs={scale.map((n) => parseMusicKey(n)?.tonic ?? -1).filter((p) => p >= 0)} tonic={key.tonic} flats={scale.some((n) => n.includes("b"))} label={`${t("Scale")}: ${scale.join(", ")}`} />}
          <p className="assist-notes">{scale.join("  ")}</p>
          <dl className="assist-facts">
            {data.relative ? <div><dt>{t("Relative")}</dt><dd>{String(data.relative)}</dd></div> : null}
            {data.camelot ? <div><dt>Camelot</dt><dd>{String(data.camelot)}</dd></div> : null}
          </dl>
          {mixes.length > 1 && <p className="assist-mixes"><span>{t("Mixes with")}</span>{mixes.filter((m) => m.camelot !== data.camelot).map((m) => <b key={m.camelot}>{m.key} <em>{m.camelot}</em></b>)}</p>}
        </div>
      </div>
      <p className="assist-chords-row">{((data.chords as string[]) ?? []).map((c) => <span key={c}>{c}</span>)}</p>
      <Source>{t("Computed")}</Source>
    </Card>
  );
}

function ChordCard({ data, i }: { data: Record<string, unknown>; i: number }) {
  const notes = (data.notes as string[]) ?? [];
  const pcs = notes.map((n) => parseMusicKey(n)?.tonic ?? -1).filter((p) => p >= 0);
  return (
    <Card i={i} className="assist-chord" icon={<KeyRound size={15} />} title={String(data.name)}>
      <ScaleKeys pcs={pcs} tonic={Number(data.root)} flats={notes.some((n) => n.includes("b"))} label={`${data.name}: ${notes.join(", ")}`} />
      <dl className="assist-facts">
        <div><dt>{t("Notes")}</dt><dd>{notes.join(" ")}</dd></div>
        <div><dt>{t("Intervals")}</dt><dd>{((data.intervals as string[]) ?? []).join(" ")}</dd></div>
      </dl>
      <Source>{t("Computed")}</Source>
    </Card>
  );
}

function ProgressionCard({ item, i, onAction }: { item: { progression?: Progression; chords?: string[]; steps?: number }; i: number; onAction: () => void }) {
  const p = item.progression;
  const [playing, setPlaying] = useState(false);
  const [player] = useState(() => new ChordPreview());
  if (!p) {
    return (
      <Card i={i} className="assist-progression" icon={<Wand2 size={15} />} title={t("Transposed chords")}>
        <p className="assist-chords-row">{(item.chords ?? []).map((c, n) => <span key={n}>{c}</span>)}</p>
        <Source>{t("Computed")}</Source>
      </Card>
    );
  }
  const toggle = () => {
    if (playing) {
      player.stop();
      setPlaying(false);
      return;
    }
    player.onEnd = () => setPlaying(false);
    player.play(runFromChords(p.forFl.map(([s, e, r, q, b]) => [s * 96, e * 96, r, q, b]), 96, 4, 4, new Options({ style: p.style })), p.bpm, true);
    setPlaying(true);
  };
  return (
    <Card i={i} className="assist-progression" icon={<Wand2 size={15} />} title={`${p.key} · ${p.style}`}>
      <p className="assist-chords-row is-bars">{p.symbols.map((c, n) => <span key={n}><small>{n + 1}</small>{c}</span>)}</p>
      <ChordRoll result={p.result} progress={-1} />
      <div className="assist-card-actions">
        <button type="button" className="assist-button" onClick={toggle}>{playing ? <Pause size={14} /> : <Play size={14} />}{t(playing ? "Stop" : "Listen")}</button>
        <button type="button" className="assist-button" onClick={onAction}><ArrowRight size={14} />{t("Put in FL")}</button>
      </div>
      <Source>{t("Made by the app's chord engine, the same as the Chords page")}</Source>
    </Card>
  );
}

function TempoCard({ data, i }: { data: Record<string, unknown>; i: number }) {
  const rows = (data.delays as { note: string; straight: number; dotted: number; triplet: number }[]) ?? [];
  const s = data.stretch as { from: number; to: number; percent: number; semitones: number } | null;
  return (
    <Card i={i} className="assist-tempo" icon={<Gauge size={15} />} title={tempoLabel(Number(data.bpm))}>
      <div className="assist-tempo-head">
        <TempoPulse bpm={Number(data.bpm)} />
        <dl className="assist-facts">
          <div><dt>{t("Half time")}</dt><dd>{String(data.half)}</dd></div>
          <div><dt>{t("Double time")}</dt><dd>{String(data.double)}</dd></div>
          <div><dt>{t("One beat")}</dt><dd>{String(data.beatMs)} ms</dd></div>
          <div><dt>{t("One bar")}</dt><dd>{String(data.barSeconds)} s</dd></div>
        </dl>
      </div>
      <table className="assist-table">
        <thead><tr><th scope="col">{t("Note")}</th><th scope="col">{t("Straight")}</th><th scope="col">{t("Dotted")}</th><th scope="col">{t("Triplet")}</th></tr></thead>
        <tbody>{rows.map((r) => <tr key={r.note}><th scope="row">{r.note}</th><td>{r.straight}</td><td>{r.dotted}</td><td>{r.triplet}</td></tr>)}</tbody>
      </table>
      {s && <p className="assist-stretch">{s.from} → {s.to} BPM: {s.percent > 0 ? "+" : ""}{s.percent}% · {s.semitones > 0 ? "+" : ""}{s.semitones} {t("semitones without time-stretch")}</p>}
      <Source>{t("Computed")} · ms</Source>
    </Card>
  );
}

function AnalysisCard({ data, i }: { data: Record<string, unknown>; i: number }) {
  const fromFile = data.source !== undefined && String(data.source).includes("file");
  const sure = typeof data.keyConfidence === "number" ? Math.round(data.keyConfidence * 100) : null;
  return (
    <Card i={i} className="assist-analysis" icon={<FileAudio size={15} />} title={t(fromFile ? "Your file" : "Measured from the preview")}>
      <dl className="assist-facts is-big">
        <div><dt>BPM</dt><dd>{data.bpm != null ? String(data.bpm) : "–"}</dd></div>
        <div><dt>{t("Key")}</dt><dd>{data.key != null ? String(data.key) : "–"}{data.camelot ? <em> {String(data.camelot)}</em> : null}</dd></div>
        {data.seconds ? <div><dt>{t("Length")}</dt><dd>{minutes(Number(data.seconds))}</dd></div> : null}
      </dl>
      {sure !== null && data.key != null && (
        <div className="assist-sure" role="img" aria-label={`${t("Key confidence")} ${sure}%`}>
          <span className="assist-sure-track"><span style={{ width: `${sure}%` }} className={sure >= 70 ? "is-high" : sure >= 40 ? "is-mid" : "is-low"} /></span>
          <small>
            {t("Key confidence")} {sure}% · {String(data.keyAgreeing)}/{String(data.keyWindows)} {t("stretches agree")}
            {data.keySecond ? ` · ${t("next closest")} ${String(data.keySecond)}` : ""}
          </small>
        </div>
      )}
      {"lufs" in data && <LoudnessMeter lufs={data.lufs as number | null} peakDb={data.peakDb as number | null} />}
      {"lufs" in data && <p className="assist-stretch">{data.lufs != null ? `${data.lufs} LUFS` : "– LUFS"} · {t("peak")} {String(data.peakDb)} dB</p>}
      <Source>{t(fromFile ? "Measured from your file on this computer; it was not uploaded" : "Measured from Deezer's 30-second preview on this computer, so it is an estimate")}</Source>
    </Card>
  );
}

function KitCard({ item, i, renderSounds }: { item: { brief: Record<string, unknown>; slots: { slot: { label: string }; samples: Sample[]; exact: boolean }[] }; i: number; renderSounds: CardProps["renderSounds"] }) {
  const brief = [item.brief.genre, item.brief.bpm ? `${item.brief.bpm} BPM` : "", item.brief.keyRoot ? `${item.brief.keyRoot}${item.brief.keyMode ? ` ${item.brief.keyMode}` : ""}` : ""].filter(Boolean).join(" · ");
  return (
    <Card i={i} className="assist-kit" icon={<Sparkles size={15} />} title={`${t("Kit")}${brief ? `: ${brief}` : ""}`}>
      {item.slots.filter((s) => s.samples.length).map((s) => (
        <div key={s.slot.label} className="assist-kit-part">
          <h4>{t(s.slot.label)}{!s.exact && <small>{t("closest in your library")}</small>}</h4>
          {renderSounds(soundList(t(s.slot.label), s.samples.slice(0, 2)))}
        </div>
      ))}
      <Source>{t("From your library")}</Source>
    </Card>
  );
}

function HelpCard({ id, i, w }: { id: string; i: number; w: Workspace }) {
  const topic = guideTopic(id.replace(/^help:/, ""));
  if (!topic) return null;
  const lang = document.documentElement.lang === "en" ? "en" : "th";
  return (
    <Card i={i} className="assist-help" icon={<BookOpen size={15} />} title={topic.title[lang]}>
      <ol className="assist-steps">{topic.steps[lang].map((s, n) => <li key={n}>{s}</li>)}</ol>
      {topic.page && <button type="button" className="assist-button" onClick={() => w.navigate(topic.page!)}><ArrowRight size={14} />{t("Open this page")}</button>}
      <Source>{t("From the app's guide")}</Source>
    </Card>
  );
}

/** A picture the assistant made, from memory or from this computer's disk. */
function Picture({ name, prompt, w }: { name: string; prompt: string; w: Workspace }) {
  const [src, setSrc] = useState<string | null>();
  useEffect(() => {
    let alive = true;
    openPicture(name).then((found) => alive && setSrc(found), () => alive && setSrc(null));
    return () => {
      alive = false;
    };
  }, [name]);
  if (src === null) return <p className="assist-action-note">{t("This picture is no longer on this computer")}</p>;
  if (!src) return <div className="assist-picture-wait" aria-hidden="true" />;
  const save = () =>
    call<string | null>("assistant_picture_save", { src, name: "R9 picture" })
      .then((path) => path && w.notify(t("Picture saved")))
      .catch((e) => w.notify(t(errorMessage(e)), true));
  return (
    <figure className="assist-picture">
      <img src={src} alt={prompt} draggable={false} />
      <button type="button" className="assist-button" onClick={() => void save()}><ArrowDownToLine size={14} />{t("Save picture")}</button>
    </figure>
  );
}

/** A button for something that changes data: nothing happens until it is pressed. */
function ActionCard({ block, ctx, i, onOutcome }: Pick<CardProps, "block" | "ctx" | "i" | "onOutcome">) {
  if (!block.call) return null;
  const { call: action, outcome } = block;
  const title = block.label || actionTitle(action, ctx.store);
  const isImage = action.name === "make_image";
  const busy = outcome?.status === "busy";
  const pictures = outcome?.pictures ?? [];
  const prompt = typeof action.args.prompt === "string" ? action.args.prompt : "";
  const go = async () => {
    onOutcome({ status: "busy", pictures });
    try {
      const done = await runAction(action, ctx);
      onOutcome({ status: "done", note: done.note, pictures: done.pictures && [...pictures, ...done.pictures] });
    } catch (e) {
      onOutcome({ status: "error", note: errorMessage(e), pictures });
    }
  };
  const done = outcome?.status === "done";
  const Icon = busy ? LoaderCircle : isImage ? Wand2 : Check;
  return (
    <Card i={i} className={`assist-action is-${outcome?.status ?? "ready"}`} icon={done ? <Check size={15} /> : isImage ? <ImageIcon size={15} /> : <Heart size={15} />} title={title}>
      {prompt && <p className="assist-prompt">{prompt}</p>}
      {pictures.map((name) => <Picture key={name} name={name} prompt={prompt} w={ctx.w} />)}
      {busy && isImage && <div className="assist-picture-wait" role="status" aria-label={t("Making the picture")}><span /><span /><span /></div>}
      {done && <p role="status" className={pictures.length ? "sr-only" : "assist-done"}><Check size={14} aria-hidden="true" />{outcome.note}</p>}
      {!done && !busy && <p className="assist-action-note">{t(isImage ? "Making a picture uses the AI quota. It starts when you press the button." : "Nothing happens until you press the button.")}</p>}
      {(!done || isImage) && (
        <div className="assist-card-actions">
          <button type="button" className={`assist-button ${done ? "" : "is-primary"}`} disabled={busy} onClick={() => void go()}>
            <Icon size={14} className={busy ? "spin" : undefined} />{done ? t("Make another one") : title}
          </button>
        </div>
      )}
      {outcome?.status === "error" && <p className="assist-action-error" role="alert">{t(outcome.note ?? "")}</p>}
    </Card>
  );
}

/** The day a page gives itself, the way the app's language writes it. */
function day(published?: string): string | undefined {
  const at = published ? new Date(published) : undefined;
  return at && !Number.isNaN(at.getTime()) ? at.toLocaleDateString(currentLanguage() === "th" ? "th-TH-u-ca-gregory" : "en-GB", { day: "numeric", month: "short", year: "numeric" }) : published;
}

/** Pages shown before "show all": the ones the answer rests on come first. */
const FEW_PAGES = 4;

/** The pages an answer used, with their real addresses. */
function SourcesCard({ pages, i }: { pages: WebPage[]; i: number }) {
  const [all, setAll] = useState(false);
  return (
    <Card i={i} className="assist-sources" icon={<Globe size={15} />} title={`${t("Sources")} (${pages.length})`}>
      <ol>
        {(all ? pages : pages.slice(0, FEW_PAGES)).map((p, n) => (
          <li key={p.ref}>
            <WebLink href={p.url}>
              <span className="assist-source-num" aria-hidden="true">{n + 1}</span>
              <strong title={p.title}>{p.title || siteOf(p.url)}</strong>
              <ExternalLink size={12} aria-hidden="true" />
            </WebLink>
            <small>{[siteOf(p.url), day(p.published), p.read && t("read in full")].filter(Boolean).join(", ")}</small>
          </li>
        ))}
      </ol>
      {pages.length > FEW_PAGES && !all && <button type="button" className="assist-button" onClick={() => setAll(true)}>{t("Show all")}</button>}
    </Card>
  );
}

const SURE: Record<Sure, { label: string; bars: number }> = {
  high: { label: "Sources agree", bars: 3 },
  medium: { label: "Fairly sure", bars: 2 },
  low: { label: "Not settled", bars: 1 },
};
function SureMark({ sure }: { sure: Sure }) {
  const { label, bars } = SURE[sure];
  return (
    <span className={`assist-surety is-${sure}`}>
      <span aria-hidden="true">{[1, 2, 3].map((n) => <i key={n} className={n <= bars ? "is-on" : ""} />)}</span>
      {t(label)}
    </span>
  );
}

/** A song's key and tempo, with every witness and what each one says. */
function SongKeyCard({ item, i }: { item: SongKeyItem; i: number }) {
  const { song, key, bpm, measured, deezerBpm, sources } = item;
  const rows = [
    ...(measured ? [{ who: t("Measured from the preview here"), url: "", id: MEASURED, key: measured.key, bpm: measured.bpm }] : []),
    ...(deezerBpm ? [{ who: "Deezer", url: "", id: "deezer.com", key: null, bpm: deezerBpm }] : []),
    ...sources.map((s) => ({ who: s.site, url: s.url, id: s.site, key: s.key, bpm: s.bpm })),
  ];
  const cell = (value: ReactNode, agrees: boolean | undefined) => (value == null ? <td className="is-none">–</td> : (
    <td className={agrees ? "is-with" : "is-against"}>{agrees ? <Check size={12} aria-label={t("agrees")} /> : <X size={12} aria-label={t("says otherwise")} />}{value}</td>
  ));
  return (
    <Card i={i} className="assist-songkey" icon={<Scale size={15} />} title={t("Key and BPM, compared")}>
      <div className="assist-song-row">
        <Cover src={song.cover} alt="" />
        <div className="assist-song-text"><strong title={song.title}>{song.title}</strong><span>{song.artist}</span></div>
        <PreviewButton song={song} />
      </div>
      <dl className="assist-verdict">
        <div>
          <dt>{t("Key")}</dt>
          <dd>{key ? <>{key.key}{key.camelot && <em>{key.camelot}</em>}</> : t("Not found")}</dd>
          {key && <SureMark sure={key.sure} />}
        </div>
        <div>
          <dt>BPM</dt>
          <dd>{bpm ? <>{bpm.bpm}{bpm.alsoCounted && <em>{t("or")} {bpm.alsoCounted}</em>}</> : t("Not found")}</dd>
          {bpm && <SureMark sure={bpm.sure} />}
        </div>
      </dl>
      {rows.length > 0 && (
        <table className="assist-table assist-witnesses">
          <thead><tr><th scope="col">{t("Source")}</th><th scope="col">{t("Key")}</th><th scope="col">BPM</th></tr></thead>
          <tbody>
            {rows.map((r, n) => (
              <tr key={n}>
                <th scope="row">{r.url ? <WebLink href={r.url}>{r.who}</WebLink> : r.who}</th>
                {cell(r.key, key?.by.includes(r.id))}
                {cell(r.bpm, bpm?.by.includes(r.id) || (r.bpm !== null && r.bpm === bpm?.alsoCounted))}
              </tr>
            ))}
          </tbody>
        </table>
      )}
      <Source>{t("Sites that copy the same analysis count as one source")}</Source>
    </Card>
  );
}

function CalcCard({ item, i }: { item: CalcItem; i: number }) {
  return (
    <Card i={i} className="assist-calc" icon={<Calculator size={15} />} title={t("Calculated")}>
      <p className="assist-sum"><span>{item.asked}</span><b>= {item.result}</b></p>
    </Card>
  );
}

function NoteCard({ note, i }: { note: NoteInfo; i: number }) {
  const pc = notePc(note.note.replace(/-?\d+$/, "")) ?? 0;
  return (
    <Card i={i} className="assist-note" icon={<AudioLines size={15} />} title={note.askedHz ? `${note.askedHz} Hz` : note.note}>
      <dl className="assist-facts is-big">
        <div><dt>{t(note.askedHz ? "Nearest note" : "Note")}</dt><dd>{note.note}{note.cents ? <em> {note.cents > 0 ? "+" : ""}{note.cents} cents</em> : null}</dd></div>
        <div><dt>{t("Frequency")}</dt><dd>{note.hz} Hz</dd></div>
        <div><dt>{t("In FL Studio")}</dt><dd>{note.flName}</dd></div>
        <div><dt>MIDI</dt><dd>{note.midi}</dd></div>
      </dl>
      <ScaleKeys pcs={[pc]} tonic={pc} flats={note.note.includes("b")} label={note.note} />
      <p className="assist-octaves">{note.octaves.map((o) => <span key={o.note} className={o.note === note.note ? "is-here" : ""}><small>{o.note}</small>{o.hz}</span>)}</p>
      <Source>{t("Computed, A4 = 440 Hz")}</Source>
    </Card>
  );
}

/** One block of an answer, drawn from its result. */
export function BlockCard(props: CardProps) {
  const { block, store, i, w, ctx, renderSounds, onOutcome } = props;
  if (block.type === "action") return <ActionCard block={block} ctx={ctx} i={i} onOutcome={onOutcome} />;
  const ref = block.ref ?? "";
  const item = store.items.get(ref) as Record<string, unknown> | undefined;
  switch (block.type) {
    case "song": {
      if (!item) return null;
      const analysis = [...store.items.values()].find((v) => (v as Record<string, unknown>)?.song === ref) as Record<string, unknown> | undefined;
      return <SongCard song={item as Song} i={i} analysis={analysis} />;
    }
    case "songs": return Array.isArray(item) ? <SongList songs={item as Song[]} i={i} title={t("Songs")} /> : null;
    case "artist": return item ? <ArtistCard artist={item as Artist} i={i} /> : null;
    case "artists": return Array.isArray(item) ? (
      <Card i={i} className="assist-artists" icon={<UserRound size={15} />} title={t("Similar artists")}>
        <ul className="assist-artist-grid">{(item as Artist[]).map((a) => <li key={a.ref}><Cover src={a.picture} alt={a.name ?? ""} round /><span>{a.name}</span></li>)}</ul>
        <Source>Deezer</Source>
      </Card>
    ) : null;
    case "key": return item ? <KeyCard data={item} i={i} /> : null;
    case "chord": return item ? <ChordCard data={item} i={i} /> : null;
    case "progression": return item ? <ProgressionCard item={item as never} i={i} onAction={() => void runAction({ name: "send_chords_to_fl", args: { chords: ref, withBass: false }, effect: "confirm" }, ctx).then((done) => w.notify(done.note)).catch((e) => w.notify(t(errorMessage(e)), true))} /> : null;
    case "tempo": return item ? <TempoCard data={item} i={i} /> : null;
    case "analysis": return item ? <AnalysisCard data={item} i={i} /> : null;
    case "kit": return item ? <KitCard item={item as never} i={i} renderSounds={renderSounds} /> : null;
    case "help": return <HelpCard id={ref} i={i} w={w} />;
    case "songkey": return item ? <SongKeyCard item={item as unknown as SongKeyItem} i={i} /> : null;
    case "calc": return item ? <CalcCard item={item as unknown as CalcItem} i={i} /> : null;
    case "note": return item ? <NoteCard note={item as unknown as NoteInfo} i={i} /> : null;
    case "sources": {
      // The pages themselves; before v1.1.28 one search with its pages inside.
      const listed = block.refs ?? (item as { pages?: (string | WebPage)[] } | undefined)?.pages ?? [];
      const pages = listed.map((p) => (typeof p === "string" ? (store.items.get(p) as WebPage | undefined) : p)).filter((p): p is WebPage => !!p?.url);
      return pages.length ? <SourcesCard pages={pages} i={i} /> : null;
    }
    case "sounds": case "similar": {
      const single = block.refs?.map((r) => store.sounds.get(r)).filter((x): x is Sample => !!x);
      const found = single?.length ? soundList(t("Sounds"), single) : (item as unknown as Found | undefined);
      return found?.samples ? <div className="assist-sounds">{renderSounds(found)}{block.type === "similar" && <Source>{t("Close by sound fingerprint, medium accuracy")}</Source>}</div> : null;
    }
    case "project": return item ? (
      <Card i={i} className="assist-project" icon={<Disc3 size={15} />} title={t("Your FL Studio project")}>
        <dl className="assist-facts is-big"><div><dt>BPM</dt><dd>{String(item.bpm)}</dd></div>{item.key ? <div><dt>{t("Key")}</dt><dd>{String(item.key)}</dd></div> : null}</dl>
        <Source>{t("Live from FL Studio")}</Source>
      </Card>
    ) : null;
    default: return null;
  }
}
