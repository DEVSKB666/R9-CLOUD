/**
 * The cards under an answer. Each is drawn from a real result in the
 * conversation's store, never from the model's words, and says where its
 * facts came from. Actions run only when their button is pressed.
 */
import { useState, type ReactNode } from "react";
import { motion } from "motion/react";
import { ArrowDownToLine, ArrowRight, BookOpen, Check, Disc3, ExternalLink, FileAudio, Gauge, Globe, Heart, ImageIcon, KeyRound, ListMusic, LoaderCircle, Music2, Pause, Play, Sparkles, UserRound, Wand2 } from "lucide-react";
import { call, errorMessage } from "../../../lib/api";
import { t } from "../../../lib/i18n";
import type { Progression } from "../../../lib/music/progression";
import { camelot, parseMusicKey } from "../../../lib/music/theory";
import { Options, runFromChords } from "../../../lib/chords/engine";
import { ChordRoll } from "../../../pages/chords/ChordRoll";
import { ChordPreview } from "../../../pages/chords/preview";
import type { Sample } from "../../../lib/types";
import type { Workspace } from "../../../hooks/useWorkspace";
import { useEffects } from "../../../motion/EffectsProvider";
import { tempoLabel } from "../../../pages/library/matchState";
import { actionTitle, runAction, type ActionContext } from "../actions";
import type { Block, Found } from "../chat";
import { guideTopic } from "../guide";
import type { Store } from "../skills";
import { CamelotWheel, LoudnessMeter, ProgressRing, ScaleKeys, TempoPulse } from "./Visuals";

type Song = Record<string, unknown> & { ref: string; title?: string; artist?: string; album?: string; cover?: string; seconds?: number; bpm?: number; released?: string; preview?: string; link?: string; genres?: string[] };
type Artist = Record<string, unknown> & { ref: string; name?: string; picture?: string; fans?: number; top?: Song[]; link?: string };

export interface CardProps {
  block: Block;
  store: Store;
  w: Workspace;
  ctx: ActionContext;
  renderSounds: (found: Found) => ReactNode;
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
function PreviewButton({ song }: { song: Song }) {
  const [state, setState] = useState<"idle" | "loading" | "playing">("idle");
  const [progress, setProgress] = useState(0);
  const play = async () => {
    if (state === "playing") {
      await call("stem_player_control", { action: "pause", value: null }).catch(() => {});
      setState("idle");
      return;
    }
    setState("loading");
    try {
      await call("music_play_preview", { song: song.ref });
      await call("stem_player_control", { action: "play", value: null });
      setState("playing");
      const tick = async () => {
        const s = await call<{ playing: boolean; position: number; duration: number }>("stem_player_status").catch(() => null);
        if (!s?.playing) {
          setState("idle");
          setProgress(0);
          return;
        }
        setProgress(s.duration ? s.position / s.duration : 0);
        window.setTimeout(() => void tick(), 120);
      };
      void tick();
    } catch {
      setState("idle");
    }
  };
  if (!song.preview) return null;
  return (
    <button type="button" className="assist-preview" onClick={() => void play()} aria-label={`${t(state === "playing" ? "Pause" : "Play preview")}: ${song.title}`}>
      <ProgressRing value={progress} />
      <span>{state === "loading" ? <LoaderCircle size={16} className="spin" /> : state === "playing" ? <Pause size={16} fill="currentColor" /> : <Play size={16} fill="currentColor" />}</span>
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
  const steps = key ? scale.map((_, n) => n) : [];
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
      <Source>{t("Computed")}{steps.length ? "" : ""}</Source>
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
          {renderSounds({ title: t(s.slot.label), filters: { kind: null, genres: [], types: [], instruments: [], bpmMin: null, bpmMax: null, key: null, text: "" }, wider: false, samples: s.samples.slice(0, 2), total: s.samples.length })}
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

/** A button for something that changes data: nothing happens until it is pressed. */
export function ActionCard({ block, ctx, i }: { block: Block; ctx: ActionContext; i: number }) {
  const [state, setState] = useState<{ status: "ready" | "busy" | "done" | "error"; note?: string }>({ status: "ready" });
  const [picture, setPicture] = useState<{ prompt: string; images: { src: string }[] } | null>(null);
  if (!block.call) return null;
  const title = block.label || actionTitle(block.call, ctx.store);
  const isImage = block.call.name === "make_image";
  const go = async () => {
    setState({ status: "busy" });
    try {
      setState({ status: "done", note: await runAction(block.call!, { ...ctx, onImage: setPicture }) });
    } catch (e) {
      setState({ status: "error", note: errorMessage(e) });
    }
  };
  return (
    <Card i={i} className={`assist-action is-${state.status} ${isImage ? "is-image" : ""}`} icon={state.status === "done" ? <Check size={15} /> : isImage ? <ImageIcon size={15} /> : <Heart size={15} />} title={title}>
      {isImage && typeof block.call.args.prompt === "string" && <p className="assist-prompt">“{block.call.args.prompt}”</p>}
      {state.status === "done" ? (
        <>
          {picture?.images.map((img, n) => (
            <figure key={n} className="assist-picture">
              <img src={img.src} alt={picture.prompt} draggable={false} />
              <a className="assist-button" href={img.src} download={`r9-picture-${n + 1}.png`}><ArrowDownToLine size={14} />{t("Save picture")}</a>
            </figure>
          ))}
          <p role="status">{state.note}</p>
        </>
      ) : (
        <>
          {state.status === "busy" && isImage ? <div className="assist-picture-wait" aria-label={t("Making the picture")}><span /><span /><span /></div> : <p className="assist-action-note">{t(isImage ? "Making a picture uses the AI quota. It starts when you press the button." : "Nothing happens until you press the button.")}</p>}
          <div className="assist-card-actions">
            <button type="button" className="assist-button is-primary" disabled={state.status === "busy"} onClick={() => void go()}>
              {state.status === "busy" ? <LoaderCircle size={14} className="spin" /> : isImage ? <Wand2 size={14} /> : <Check size={14} />}{title}
            </button>
          </div>
          {state.status === "error" && <p className="assist-action-error" role="alert">{state.note}</p>}
        </>
      )}
    </Card>
  );
}

/** The pages an answer used, with their real addresses. */
function SourcesCard({ item, store, i }: { item: { query: string; pages: { ref: string; title: string; url: string; snippet: string; published?: string }[] }; store: Store; i: number }) {
  const host = (url: string) => {
    try {
      return new URL(url).hostname.replace(/^www\./, "");
    } catch {
      return url;
    }
  };
  const pages = item.pages.map((p) => ({ ...p, read: !!(store.items.get(p.ref) as { text?: string } | undefined)?.text }));
  return (
    <Card i={i} className="assist-sources" icon={<Globe size={15} />} title={t("Sources")}>
      <ol>
        {pages.map((p) => (
          <li key={p.ref}>
            <WebLink href={p.url}>
              <span className="assist-source-num" aria-hidden="true">{pages.indexOf(p) + 1}</span>
              <strong title={p.title}>{p.title || host(p.url)}</strong>
              <ExternalLink size={11} />
            </WebLink>
            <small>{host(p.url)}{p.published ? ` · ${p.published}` : ""}{p.read ? ` · ${t("read in full")}` : ""}</small>
          </li>
        ))}
      </ol>
      <Source>{t("Searched the web")}: “{item.query}”</Source>
    </Card>
  );
}

/** One block of an answer, drawn from its result. */
export function BlockCard(props: CardProps) {
  const { block, store, i, w, ctx, renderSounds } = props;
  if (block.type === "action") return <ActionCard block={block} ctx={ctx} i={i} />;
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
    case "progression": return item ? <ProgressionCard item={item as never} i={i} onAction={() => void runAction({ name: "send_chords_to_fl", args: { chords: ref, withBass: false }, effect: "confirm" }, ctx).then((m) => w.notify(m)).catch((e) => w.notify(errorMessage(e), true))} /> : null;
    case "tempo": return item ? <TempoCard data={item} i={i} /> : null;
    case "analysis": return item ? <AnalysisCard data={item} i={i} /> : null;
    case "kit": return item ? <KitCard item={item as never} i={i} renderSounds={renderSounds} /> : null;
    case "help": return <HelpCard id={ref} i={i} w={w} />;
    case "sources": return item && Array.isArray((item as { pages?: unknown }).pages) ? <SourcesCard item={item as never} store={store} i={i} /> : null;
    case "sounds": case "similar": {
      const found = item as unknown as Found | undefined;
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
