import { useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import {
  ArrowRight,
  ArrowUp,
  BookOpen,
  Check,
  FileAudio,
  GripVertical,
  History,
  KeyRound,
  ListMusic,
  LoaderCircle,
  Maximize2,
  MessageCircle,
  Minimize2,
  Music2,
  Pause,
  Play,
  RotateCcw,
  ShieldCheck,
  Sparkles,
  Square,
  SquarePen,
  ThumbsDown,
  ThumbsUp,
  Trash2,
  Wand2,
  X,
} from "lucide-react";
import { isTauri } from "@tauri-apps/api/core";
import { IconButton } from "../../components/ui/Primitives";
import { PackArt } from "../../components/ui/Waveform";
import { useSamplePlayback } from "../../hooks/playback";
import type { Workspace } from "../../hooks/useWorkspace";
import { requireAccount } from "../../lib/account";
import { call } from "../../lib/api";
import { t } from "../../lib/i18n";
import { setAiResult } from "../../lib/search/aiSearch";
import type { Sample } from "../../lib/types";
import { useEffects } from "../../motion/EffectsProvider";
import { tempoLabel, usable, useProjectMatch } from "../../pages/library/matchState";
import { SoundActions, type Delivery } from "../shell/SoundActions";
import { BlockCard } from "./blocks/Cards";
import {
  MAX_QUESTION,
  addFile,
  ask,
  chatStore,
  clearChat,
  clearHistory,
  deleteHistory,
  filterLabels,
  listHistory,
  openHistory,
  rate,
  searchQuery,
  setAccount,
  setOpen,
  setWide,
  stop,
  takeFailed,
  takeQueued,
  toggleOpen,
  useChat,
  type ChatContext,
  type Found,
  type HistoryItem,
  type Turn,
} from "./chat";
import "./assistant.css";

interface Props {
  w: Workspace;
  delivery: Pick<Delivery, "prepare" | "drag">;
  onDetails: (sample: Sample) => void;
}

const AUDIO = /\.(wav|mp3|flac|aiff?|m4a|ogg)$/i;

/** Opens and closes the assistant, from the top bar. */
export function AssistantButton({ w }: { w: Workspace }) {
  const { turns, open } = useChat();
  // Out of today's answers: a conversation already going stays readable.
  if (!w.aiChat && !open && !turns.length) return null;
  return (
    <button type="button" className="assistant-button" data-assistant-trigger aria-expanded={open} onClick={toggleOpen} title={`${t("Ask the assistant")} (⌘J)`}>
      <MessageCircle size={17} />
      <span>{t("Assistant")}</span>
    </button>
  );
}

/** The conversation, floating above the page. It stays open while the pages under it change. */
export function Assistant({ w, delivery, onDetails }: Props) {
  const { level } = useEffects();
  const { open, wide } = useChat();
  // Another account must not read this conversation, nor its history.
  const user = w.session.authenticated ? w.session.userId : undefined;
  useEffect(() => setAccount(user), [user]);
  // ⌘J / Ctrl+J opens and closes the assistant, unless shortcuts are off.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (w.preferences?.keyboardShortcuts === false) return;
      if ((e.metaKey || e.ctrlKey) && !e.shiftKey && e.key.toLowerCase() === "j") {
        e.preventDefault();
        toggleOpen();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [w.preferences?.keyboardShortcuts]);
  const close = () => {
    setOpen(false);
    document.querySelector<HTMLElement>("[data-assistant-trigger]")?.focus();
  };
  const move = level === "full" ? { opacity: 0, x: wide ? 24 : 0, y: wide ? 0 : 16, scale: wide ? 1 : 0.97 } : { opacity: 0 };
  return (
    <AnimatePresence initial={false}>
      {open && (
        <motion.section className="assistant" data-wide={wide} role="dialog" aria-label={t("Assistant")}
          initial={level === "off" ? false : move} animate={{ opacity: 1, x: 0, y: 0, scale: 1 }} exit={level === "off" ? undefined : { ...move, transition: { duration: 0.14 } }}
          transition={{ duration: 0.22, ease: [0.2, 0.8, 0.2, 1] }}
          onKeyDown={(e) => {
            // Escape in the sound menu closes only the menu.
            if (e.key === "Escape" && !e.defaultPrevented && e.currentTarget.contains(e.target as Node)) close();
          }}>
          <Conversation w={w} delivery={delivery} onDetails={onDetails} onClose={close} />
        </motion.section>
      )}
    </AnimatePresence>
  );
}

/** What the assistant can do, as a map of example questions. */
const CAN_DO: { icon: typeof Music2; title: string; ideas: string[] }[] = [
  { icon: Music2, title: "Songs", ideas: ["What is the BPM and key of Blinding Lights?", "Who sounds like Illenium?"] },
  { icon: KeyRound, title: "Keys and chords", ideas: ["Which keys mix with A minor?", "Make lo-fi chords in D minor"] },
  { icon: ListMusic, title: "Your library", ideas: ["Build me a trap kit at 140 BPM", "Find a kick that fits my project"] },
  { icon: Wand2, title: "Tempo and mixing", ideas: ["Delay times at 128 BPM", "How do I make my 808 cut through?"] },
  { icon: BookOpen, title: "The app", ideas: ["How do I split stems?", "How do I connect FL Studio?"] },
];

function Conversation({ w, delivery, onDetails, onClose }: Props & { onClose: () => void }) {
  const { turns, busy, wide, files } = useChat();
  const { project } = useProjectMatch();
  const [text, setText] = useState("");
  const [showHistory, setShowHistory] = useState(false);
  const [dropping, setDropping] = useState(false);
  const field = useRef<HTMLTextAreaElement>(null);
  const log = useRef<HTMLDivElement>(null);
  useEffect(() => {
    field.current?.focus();
  }, []);
  // A new question or answer comes into view from its top.
  const last = turns.at(-1);
  useEffect(() => {
    const box = log.current;
    const turn = box?.lastElementChild as HTMLElement | null;
    if (box && turn && last) box.scrollTop = turn.offsetTop - box.offsetTop - 8;
  }, [last?.id, last?.answer, last?.error, last?.steps.length]);

  const bpm = usable(project?.bpm) ? project.bpm : undefined;
  // Names of the user's own files stay on this computer.
  const sound = w.selected?.source === "cloud" ? w.selected : undefined;
  const context: ChatContext = { projectBpm: bpm, projectKey: (bpm && project?.key) || undefined, sound: sound?.name.slice(0, 160) };
  const known = [bpm && `${t("your project at")} ${tempoLabel(bpm)}${project?.key ? ` ${project.key}` : ""}`, sound && `${t("the sound")} ${sound.name}`].filter(Boolean);

  const send = async (question: string) => {
    if (busy || !question.trim() || !requireAccount(() => void send(question))) return;
    setText("");
    setShowHistory(false);
    const play = await ask(question, context, { hideDemo: w.preferences?.showDemoSounds === false, project: project ?? null, web: w.aiWeb === true, images: w.aiImages === true });
    if (play) void w.play(play);
  };
  // A question asked from a sound's menu, waiting for the panel.
  useEffect(() => {
    const queued = takeQueued();
    if (queued) void send(queued);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // A file dropped on the panel is measured here; it is not uploaded.
  useEffect(() => {
    if (!isTauri()) return;
    let unlisten: (() => void) | undefined;
    let alive = true;
    void import("@tauri-apps/api/webview").then(({ getCurrentWebview }) =>
      getCurrentWebview()
        .onDragDropEvent((event) => {
          const panel = document.querySelector(".assistant");
          const p = event.payload;
          const inside = "position" in p && panel ? (() => {
            const r = panel.getBoundingClientRect();
            const x = p.position.x / devicePixelRatio, y = p.position.y / devicePixelRatio;
            return x >= r.left && x <= r.right && y >= r.top && y <= r.bottom;
          })() : false;
          if (p.type === "enter" || p.type === "over") setDropping(inside);
          else if (p.type === "leave") setDropping(false);
          else if (p.type === "drop") {
            setDropping(false);
            if (!inside) return;
            const file = p.paths.find((path) => AUDIO.test(path));
            if (!file) return w.notify(t("Choose an audio file (WAV, MP3, FLAC, AIFF, M4A, OGG)"), true);
            const ref = addFile(file);
            void send(`${t("Analyse the file I dropped")} [${ref}]`);
          }
        })
        .then((stop) => {
          if (alive) unlisten = stop;
          else stop();
        }),
    );
    return () => {
      alive = false;
      unlisten?.();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const ctx = useMemo(() => ({ w, prepare: (s: Sample) => delivery.prepare(s), store: chatStore(), files: new Map(files) }), [w, delivery, files, turns.length]);
  return (
    <>
      <header>
        <Sparkles size={17} />
        <h2>{t("Assistant")}</h2>
        <IconButton label="History" aria-pressed={showHistory} onClick={() => setShowHistory((v) => !v)}><History size={16} /></IconButton>
        {turns.length > 0 && <IconButton label="New conversation" onClick={() => { clearChat(); setShowHistory(false); field.current?.focus(); }}><SquarePen size={16} /></IconButton>}
        <IconButton label={wide ? "Make smaller" : "Make larger"} onClick={() => setWide(!wide)}>{wide ? <Minimize2 size={16} /> : <Maximize2 size={16} />}</IconButton>
        <IconButton label="Close" onClick={onClose}><X size={17} /></IconButton>
      </header>
      {showHistory ? (
        <HistoryList onOpen={async (id) => { await openHistory(id); setShowHistory(false); }} />
      ) : (
        <div className={`assistant-log ${dropping ? "is-dropping" : ""}`} role="log" aria-label={t("Conversation")} ref={log} tabIndex={0}>
          {turns.length === 0 && (
            <div className="assistant-empty">
              <p>{t("Ask anything about music: songs, keys, chords, tempo, your library or the app. Every number comes from real data, and I say so when I cannot find it.")}</p>
              <div className="assistant-cando">
                {CAN_DO.map(({ icon: Icon, title, ideas }) => (
                  <section key={title}>
                    <h3><Icon size={14} aria-hidden="true" />{t(title)}</h3>
                    {ideas.map((idea) => <button key={idea} type="button" onClick={() => void send(t(idea))}>{t(idea)}</button>)}
                  </section>
                ))}
              </div>
              <p className="assistant-trust"><ShieldCheck size={14} aria-hidden="true" />{t("Downloads, chords into FL and favourites wait for your OK. Drop an audio file here to measure it; it is not uploaded.")}</p>
            </div>
          )}
          {turns.map((turn) => (
            <Exchange key={turn.id} turn={turn} w={w} delivery={delivery} onDetails={onDetails} ctx={ctx} onAsk={(q) => void send(q)} latestId={turns.at(-1)?.id}
              onRetry={() => { const again = takeFailed(turn.id); if (again) void send(again); }} />
          ))}
          {dropping && <div className="assistant-drop" aria-hidden="true"><FileAudio size={28} /><span>{t("Drop to measure BPM, key and loudness")}</span></div>}
        </div>
      )}
      <form onSubmit={(e) => { e.preventDefault(); void send(text); }}>
        {known.length > 0 && <p className="assistant-known" title={known.join(", ")}>{t("Sent with your question")}: {known.join(", ")}</p>}
        <div className="assistant-field">
          <textarea ref={field} rows={1} value={text} maxLength={MAX_QUESTION} placeholder={t("Ask about a song, a key, a sound or the app")} aria-label={t("Your question")}
            onChange={(e) => setText(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
                e.preventDefault();
                void send(text);
              }
            }} />
          {isTauri() && (
            <IconButton label="Analyse an audio file" onClick={async () => {
              const path = await call<string | null>("stems_pick_file").catch(() => null);
              if (path) void send(`${t("Analyse the file I dropped")} [${addFile(path)}]`);
            }}><FileAudio size={16} /></IconButton>
          )}
          {busy
            ? <button type="button" className="assistant-send" onClick={() => { const back = stop(); if (back && !text) setText(back); }} aria-label={t("Stop")} title={t("Stop")}><Square size={13} fill="currentColor" /></button>
            : <button type="submit" className="assistant-send" disabled={!text.trim()} aria-label={t("Send")} title={t("Send")}><ArrowUp size={18} /></button>}
        </div>
      </form>
    </>
  );
}

function HistoryList({ onOpen }: { onOpen: (id: string) => void }) {
  const [items, setItems] = useState<HistoryItem[] | null>(null);
  const reload = () => void listHistory().then(setItems);
  useEffect(reload, []);
  return (
    <div className="assistant-log assistant-history" aria-label={t("History")}>
      <div className="assistant-history-head">
        <h3>{t("Past conversations")}</h3>
        {items?.length ? <button type="button" className="assist-button" onClick={() => void clearHistory().then(reload)}><Trash2 size={14} />{t("Delete all")}</button> : null}
      </div>
      <p className="assistant-note">{t("Kept on this computer only, for this account.")}</p>
      {items === null ? <p className="assistant-waiting"><LoaderCircle size={15} className="spin" />{t("Loading…")}</p> : !items.length ? <p className="assistant-note">{t("No conversations yet.")}</p> : (
        <ul>
          {items.map((h) => (
            <li key={h.id}>
              <button type="button" className="assistant-history-open" onClick={() => onOpen(h.id)}>
                <strong>{h.title}</strong>
                <small>{new Date(h.updated).toLocaleString()} · {h.turns} {t("questions")}</small>
              </button>
              <IconButton label="Delete conversation" onClick={() => void deleteHistory(h.id).then(reload)}><Trash2 size={15} /></IconButton>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

/** Names of the skills, as the steps show them while they run. */
const STEP_NAMES: Record<string, string> = {
  search_sounds: "Searched your library", build_kit: "Built a kit from your library", project_now: "Asked FL Studio", similar_sounds: "Found similar sounds",
  find_song: "Searched Deezer", song_details: "Read the song on Deezer", analyze_song: "Measured the preview", artist_info: "Read the artist on Deezer",
  similar_artists: "Found related artists", charts: "Read Deezer's chart", analyze_file: "Measured your file", key_info: "Worked out the key",
  chord_info: "Worked out the chord", tempo_math: "Worked out the tempo", transpose: "Transposed the chords", make_chords: "Made the chords", app_help: "Read the app guide",
  web_search: "Searched the web", read_page: "Read a page in full",
};

/** While it works: an orb that breathes and the stage it is at, then the next one. */
function Thinking({ steps }: { steps: number }) {
  const { level } = useEffects();
  const still = level === "off";
  const stage = steps === 0 ? "Planning what to look up" : steps < 3 ? "Gathering the facts" : "Checking the facts before answering";
  return (
    <div className="assistant-thinking" role="status" aria-live="polite">
      <span className="assistant-orb" aria-hidden="true">
        {[0, 1, 2].map((n) => (
          <motion.i key={n} animate={still ? undefined : { scale: [1, 1.6, 1], opacity: [0.7, 0, 0.7] }} transition={still ? undefined : { duration: 1.8, delay: n * 0.6, repeat: Infinity, ease: "easeOut" }} />
        ))}
        <Sparkles size={14} />
      </span>
      <AnimatePresence mode="wait">
        <motion.span key={stage} className="assistant-stage" initial={still ? false : { opacity: 0, y: 6 }} animate={{ opacity: 1, y: 0 }} exit={still ? undefined : { opacity: 0, y: -6 }} transition={{ duration: 0.22 }}>
          {t(stage)}
          {!still && <span className="assistant-dots" aria-hidden="true"><i /><i /><i /></span>}
        </motion.span>
      </AnimatePresence>
    </div>
  );
}

/** The answer appears word by word once, then stays. Screen readers get it whole at once. */
function TypedAnswer({ text, fresh }: { text: string; fresh: boolean }) {
  const { level } = useEffects();
  const words = useMemo(() => text.split(/(\s+)/), [text]);
  const [shown, setShown] = useState(fresh && level !== "off" ? 0 : words.length);
  useEffect(() => {
    if (shown >= words.length) return;
    const id = window.setTimeout(() => setShown((n) => Math.min(words.length, n + 2)), 24);
    return () => window.clearTimeout(id);
  }, [shown, words.length]);
  return (
    <p className="assistant-answer">
      <span aria-hidden={shown < words.length}>{words.slice(0, shown).join("")}{shown < words.length && <span className="assistant-caret" />}</span>
      {shown < words.length && <span className="sr-only">{text}</span>}
    </p>
  );
}

function Exchange({ turn, w, delivery, onDetails, onRetry, ctx, onAsk, latestId }: Props & { turn: Turn; onRetry: () => void; ctx: Parameters<typeof BlockCard>[0]["ctx"]; onAsk: (q: string) => void; latestId?: number }) {
  const store = chatStore();
  const steps = turn.steps.filter((s) => STEP_NAMES[s.name]);
  return (
    <article className="assistant-turn">
      <p className="assistant-question">{turn.question.replace(/\s*\[file:\d+\]$/, "")}</p>
      {steps.length > 0 && (
        <ol className="assistant-steps" aria-label={t("What the assistant did")}>
          {steps.map((s, n) => (
            <motion.li key={n} initial={{ opacity: 0, x: -6 }} animate={{ opacity: 1, x: 0 }} className={s.ok ? "" : "is-failed"}>
              {s.ok ? <Check size={12} /> : <X size={12} />}{t(STEP_NAMES[s.name]!)}
            </motion.li>
          ))}
          {!turn.answer && !turn.error && <li className="is-running"><LoaderCircle size={12} className="spin" />{t("Working…")}</li>}
        </ol>
      )}
      {!turn.answer && !turn.error && <Thinking steps={steps.length} />}
      {turn.error ? (
        <div className="assistant-error" role="alert">
          <span>{t(turn.error)}</span>
          <button type="button" onClick={onRetry}><RotateCcw size={13} />{t("Try again")}</button>
        </div>
      ) : turn.answer ? (
        <>
          {turn.answer.text && <TypedAnswer text={turn.answer.text} fresh={turn.id === latestId} />}
          {turn.answer.checked === "cut" && <p className="assistant-checked"><ShieldCheck size={13} aria-hidden="true" />{t("A claim the results did not show was taken out.")}</p>}
          {turn.answer.verified?.ok === true && <p className="assistant-checked is-ok"><ShieldCheck size={13} aria-hidden="true" />{t("A second AI checked this answer against the sources.")}</p>}
          {turn.answer.verified?.ok === false && <p className="assistant-checked is-warn" role="note"><ShieldCheck size={13} aria-hidden="true" />{t("A second AI found a problem")}: {turn.answer.verified.problem ?? ""}</p>}
          {turn.answer.blocks.map((block, i) => (
            <BlockCard key={i} block={block} store={store} w={w} ctx={ctx} i={i}
              renderSounds={(found) => <Results found={found} w={w} delivery={delivery} onDetails={onDetails} />} />
          ))}
          {turn.answer.found.map((found, i) => <Results key={`f${i}`} found={found} w={w} delivery={delivery} onDetails={onDetails} />)}
          <div className="assistant-after">
            {turn.answer.followUps.map((q) => <button key={q} type="button" className="assistant-follow" onClick={() => onAsk(q)}>{q}<ArrowRight size={13} /></button>)}
            <span className="assistant-rate" role="group" aria-label={t("Was this helpful?")}>
              <IconButton label="Helpful" aria-pressed={turn.rating === "up"} disabled={!!turn.rating} onClick={() => void rate(turn.id, "up")}><ThumbsUp size={14} /></IconButton>
              <IconButton label="Not helpful" aria-pressed={turn.rating === "down"} disabled={!!turn.rating} onClick={() => void rate(turn.id, "down")}><ThumbsDown size={14} /></IconButton>
            </span>
          </div>
        </>
      ) : null}
    </article>
  );
}

function Results({ found, w, delivery, onDetails }: Omit<Props, "delivery"> & { delivery: Props["delivery"]; found: Found }) {
  const labels = filterLabels(found.filters);
  const title = found.title || labels.join(", ");
  const showAll = () => {
    w.navigate("library");
    w.searchFor(found.filters.text);
    w.setQuery((q) => ({ ...q, ...searchQuery(found.filters), offset: 0 }));
    setAiResult({ sentence: title, filters: found.filters, removed: [] });
  };
  return (
    <section className="assistant-found" aria-label={title}>
      <h3>{title}</h3>
      {labels.length > 0 && <p className="assistant-filters">{labels.join(", ")}</p>}
      {found.wider && <p className="assistant-note">{t("Nothing matched everything, so the search was widened.")}</p>}
      {found.samples.length ? (
        <>
          <ul>{found.samples.map((s) => <SoundLine key={s.id} s={s} w={w} delivery={delivery} onDetails={onDetails} />)}</ul>
          {labels.length > 0 && <button type="button" className="assistant-all" onClick={showAll}>{t("Show in the library")} ({found.total.toLocaleString()})<ArrowRight size={14} /></button>}
        </>
      ) : <p className="assistant-note">{t("Your library has no sound like this yet.")}</p>}
    </section>
  );
}

function SoundLine({ s, w, delivery, onDetails }: Props & { s: Sample }) {
  const audio = useSamplePlayback(s.id);
  const meta = [s.bpm ? tempoLabel(s.bpm) : "", s.key ?? ""].filter(Boolean).join("  ");
  return (
    <li className={audio.playing ? "is-playing" : ""}>
      <button type="button" className="assistant-play" onClick={() => void w.toggle(s)} aria-label={`${t(audio.playing ? "Pause" : "Preview")}: ${s.name}`}>
        <PackArt small name={s.pack} color={s.color} coverAssetId={s.coverAssetId} />
        <span>{w.busy === s.id ? <LoaderCircle size={15} className="spin" /> : audio.playing ? <Pause size={15} fill="currentColor" /> : <Play size={15} fill="currentColor" />}</span>
      </button>
      <span className="assistant-sound">
        <strong title={s.name}>{s.name}</strong>
        <small>{meta || s.pack}</small>
      </span>
      <button type="button" className="drag-handle" aria-label={`${t("Drag into your DAW")}: ${s.name}`} title={t("Drag into your DAW")} aria-describedby="drag-help"
        onClick={(e) => { if (e.detail === 0) void delivery.prepare(s); }}
        onPointerDown={(e) => {
          if (e.button !== 0) return;
          e.preventDefault();
          void delivery.drag(s);
        }}>
        <GripVertical size={17} />
      </button>
      <SoundActions sample={s} workspace={w} delivery={delivery} onDetails={onDetails} />
    </li>
  );
}
