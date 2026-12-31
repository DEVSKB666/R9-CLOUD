import { useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import {
  ArrowUp,
  BookOpen,
  FileAudio,
  Globe,
  History,
  ImageIcon,
  KeyRound,
  ListMusic,
  LoaderCircle,
  Maximize2,
  MessageCircle,
  Minimize2,
  Music2,
  ShieldCheck,
  Square,
  SquarePen,
  Trash2,
  Wand2,
  X,
} from "lucide-react";
import { isTauri } from "@tauri-apps/api/core";
import { IconButton } from "../../components/ui/Primitives";
import { requireAccount } from "../../lib/account";
import { call } from "../../lib/api";
import { currentLanguage, t } from "../../lib/i18n";
import type { Sample } from "../../lib/types";
import type { Workspace } from "../../hooks/useWorkspace";
import { useEffects } from "../../motion/EffectsProvider";
import { tempoLabel, usable, useProjectMatch } from "../../pages/library/matchState";
import type { ActionContext } from "./actions";
import { SunMark } from "./blocks/Visuals";
import {
  MAX_QUESTION,
  addFile,
  ask,
  chatStore,
  clearChat,
  clearHistory,
  deleteHistory,
  listHistory,
  openHistory,
  retry,
  setAccount,
  setOpen,
  setWide,
  stop,
  takeQueued,
  toggleOpen,
  useChat,
  type ChatContext,
  type HistoryItem,
} from "./chat";
import { Exchange } from "./Exchange";
import { showInLibrary, type SoundProps } from "./Sounds";
import "./assistant.css";

type Props = SoundProps;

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
const CAN_DO: { icon: typeof Music2; title: string; ideas: string[]; needs?: "web" | "images" }[] = [
  { icon: Music2, title: "Songs", ideas: ["What is the BPM and key of Blinding Lights?", "Who sounds like Illenium?"] },
  { icon: Globe, title: "Any subject", ideas: ["Why is the sky orange at sunset?", "What is new in the latest FL Studio?"], needs: "web" },
  { icon: KeyRound, title: "Keys and chords", ideas: ["Which keys mix with A minor?", "Make lo-fi chords in D minor"] },
  { icon: ListMusic, title: "Your library", ideas: ["Build me a trap kit at 140 BPM", "Find a kick that fits my project"] },
  { icon: Wand2, title: "Tempo and mixing", ideas: ["Delay times at 128 BPM", "How do I make my 808 cut through?"] },
  { icon: ImageIcon, title: "Pictures", ideas: ["Make cover art of a calm sea at sunset, retro style"], needs: "images" },
  { icon: BookOpen, title: "The app", ideas: ["How do I split stems?", "How do I connect FL Studio?"] },
];

function Conversation({ w, delivery, onDetails, onClose }: Props & { onClose: () => void }) {
  const { turns, busy, wide, files, id } = useChat();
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
    if (box && turn && last) box.scrollTop = turn.offsetTop - 12;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [last?.id, !!last?.answer, last?.error]);

  const bpm = usable(project?.bpm) ? project.bpm : undefined;
  // Names of the user's own files stay on this computer.
  const sound = w.selected?.source === "cloud" ? w.selected : undefined;
  const context: ChatContext = { projectBpm: bpm, projectKey: (bpm && project?.key) || undefined, sound: sound?.name.slice(0, 160) };
  const known = [bpm && `${t("your project at")} ${tempoLabel(bpm)}${project?.key ? ` ${project.key}` : ""}`, sound && `${t("the sound")} ${sound.name}`].filter(Boolean);

  const web = w.aiWeb === true;
  const images = w.aiImages === true;
  const env = () => ({
    hideDemo: w.preferences?.showDemoSounds === false,
    project: project ?? null,
    web,
    images,
    show: { play: (s: Sample) => void w.play(s), page: w.navigate, library: (found: Parameters<typeof showInLibrary>[1]) => showInLibrary(w, found) },
  });
  const send = async (question: string) => {
    if (busy || !question.trim() || !requireAccount(() => void send(question))) return;
    setText("");
    setShowHistory(false);
    const play = await ask(question, context, env());
    if (play) void w.play(play);
  };
  const again = async (failed: number) => {
    if (!requireAccount(() => void again(failed))) return;
    const play = await retry(failed, context, env());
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

  // Another conversation has another store.
  const ctx = useMemo((): ActionContext => ({ w, prepare: (s) => delivery.prepare(s), store: chatStore(), files: new Map(files) }), [w, delivery, files, id]);
  return (
    <>
      <header>
        <SunMark size={24} />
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
              <p>{t(web
                ? "Ask anything: songs, keys, chords, your library, the app, or any other subject. Facts come from real sources you can open, and I say so when I cannot find one."
                : "Ask anything about music: songs, keys, chords, tempo, your library or the app. Every number comes from real data, and I say so when I cannot find it.")}</p>
              <div className="assistant-cando">
                {CAN_DO.filter(({ needs }) => !needs || (needs === "web" ? web : images)).map(({ icon: Icon, title, ideas }) => (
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
            <Exchange key={turn.id} turn={turn} w={w} delivery={delivery} onDetails={onDetails} ctx={ctx} onAsk={(q) => void send(q)} onRetry={() => void again(turn.id)} />
          ))}
          {dropping && <div className="assistant-drop" aria-hidden="true"><FileAudio size={28} /><span>{t("Drop to measure BPM, key and loudness")}</span></div>}
        </div>
      )}
      <form onSubmit={(e) => { e.preventDefault(); void send(text); }}>
        {known.length > 0 && <p className="assistant-known" title={known.join(", ")}>{t("Sent with your question")}: {known.join(", ")}</p>}
        <div className="assistant-field">
          <textarea ref={field} rows={1} value={text} maxLength={MAX_QUESTION} placeholder={t(web ? "Ask anything" : "Ask about a song, a key, a sound or the app")} aria-label={t("Your question")}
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

/** When a conversation was last used, the way the app's language writes it. */
const lastUsed = (at: number) => new Date(at).toLocaleString(currentLanguage() === "th" ? "th-TH-u-ca-gregory" : "en-GB", { dateStyle: "medium", timeStyle: "short" });

function HistoryList({ onOpen }: { onOpen: (id: string) => void }) {
  const [items, setItems] = useState<HistoryItem[] | null>(null);
  const [sure, setSure] = useState(false);
  const reload = () => void listHistory().then(setItems);
  useEffect(reload, []);
  return (
    <div className="assistant-log assistant-history" aria-label={t("History")}>
      <div className="assistant-history-head">
        <h3>{t("Past conversations")}</h3>
        {items?.length && !sure ? <button type="button" className="assist-button" onClick={() => setSure(true)}><Trash2 size={14} />{t("Delete all")}</button> : null}
      </div>
      {sure ? (
        <div className="assistant-history-sure" role="alertdialog" aria-label={t("Delete all")}>
          <p>{t("Every conversation and the pictures made in them will be deleted. This cannot be undone.")}</p>
          <div className="assist-card-actions">
            <button type="button" className="assist-button is-danger" onClick={() => void clearHistory().then(() => { setSure(false); reload(); })}><Trash2 size={14} />{t("Delete all")}</button>
            <button type="button" className="assist-button" autoFocus onClick={() => setSure(false)}>{t("Cancel")}</button>
          </div>
        </div>
      ) : <p className="assistant-note">{t("Kept on this computer only, for this account.")}</p>}
      {items === null ? <p className="assistant-waiting"><LoaderCircle size={15} className="spin" />{t("Loading…")}</p> : !items.length ? <p className="assistant-note">{t("No conversations yet.")}</p> : (
        <ul>
          {items.map((h) => (
            <li key={h.id}>
              <button type="button" className="assistant-history-open" onClick={() => onOpen(h.id)}>
                <strong>{h.title}</strong>
                <small>{lastUsed(h.updated)}, {h.turns} {t("questions")}</small>
              </button>
              <IconButton label="Delete conversation" onClick={() => void deleteHistory(h.id).then(reload)}><Trash2 size={15} /></IconButton>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
