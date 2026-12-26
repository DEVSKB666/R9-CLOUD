import { useEffect, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { ArrowRight, ArrowUp, GripVertical, LoaderCircle, MessageCircle, Pause, Play, RotateCcw, Sparkles, Square, SquarePen, X } from "lucide-react";
import { IconButton } from "../../components/ui/Primitives";
import { PackArt } from "../../components/ui/Waveform";
import { useSamplePlayback } from "../../hooks/playback";
import type { Workspace } from "../../hooks/useWorkspace";
import { requireAccount } from "../../lib/account";
import { t } from "../../lib/i18n";
import { setAiResult } from "../../lib/search/aiSearch";
import type { Sample } from "../../lib/types";
import { useEffects } from "../../motion/EffectsProvider";
import { tempoLabel, usable, useProjectMatch } from "../../pages/library/matchState";
import { SoundActions, type Delivery } from "../shell/SoundActions";
import { MAX_QUESTION, ask, clearChat, filterLabels, searchQuery, stop, takeFailed, useChat, type ChatContext, type Found, type Turn } from "./chat";
import "./assistant.css";

interface Props {
  w: Workspace;
  delivery: Pick<Delivery, "prepare" | "drag">;
  onDetails: (sample: Sample) => void;
}

/** Opens and closes the assistant, from the top bar. */
export function AssistantButton({ w, open, onToggle }: { w: Workspace; open: boolean; onToggle: () => void }) {
  const { turns } = useChat();
  // Out of today's answers: a conversation already going stays readable.
  if (!w.aiChat && !open && !turns.length) return null;
  return (
    <button type="button" className="assistant-button" data-assistant-trigger aria-expanded={open} onClick={onToggle} title={t("Ask the assistant")}>
      <MessageCircle size={17} />
      <span>{t("Assistant")}</span>
    </button>
  );
}

/** The conversation, floating above the page. It stays open while the pages under it change. */
export function Assistant({ w, delivery, onDetails, open, onClose }: Props & { open: boolean; onClose: () => void }) {
  const { level } = useEffects();
  // Another account must not read this conversation.
  const user = w.session.authenticated ? w.session.userId : undefined;
  const lastUser = useRef(user);
  useEffect(() => {
    if (lastUser.current && lastUser.current !== user) clearChat();
    lastUser.current = user;
  }, [user]);
  const close = () => {
    onClose();
    document.querySelector<HTMLElement>("[data-assistant-trigger]")?.focus();
  };
  const move = level === "full" ? { opacity: 0, y: 16, scale: 0.97 } : { opacity: 0 };
  return (
    <AnimatePresence initial={false}>
      {open && (
        <motion.section className="assistant" role="dialog" aria-label={t("Assistant")}
          initial={level === "off" ? false : move} animate={{ opacity: 1, y: 0, scale: 1 }} exit={level === "off" ? undefined : move}
          transition={{ duration: 0.2, ease: [0.2, 0.8, 0.2, 1] }}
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

function Conversation({ w, delivery, onDetails, onClose }: Props & { onClose: () => void }) {
  const { turns, busy } = useChat();
  const { project } = useProjectMatch();
  const [text, setText] = useState("");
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
  }, [last?.id, last?.answer, last?.error]);

  const bpm = usable(project?.bpm) ? project.bpm : undefined;
  // Names of the user's own files stay on this computer.
  const sound = w.selected?.source === "cloud" ? w.selected : undefined;
  const context: ChatContext = { projectBpm: bpm, projectKey: (bpm && project?.key) || undefined, sound: sound?.name.slice(0, 160) };
  const known = [bpm && `${t("your project at")} ${tempoLabel(bpm)}${project?.key ? ` ${project.key}` : ""}`, sound && `${t("the sound")} ${sound.name}`].filter(Boolean);

  const send = async (question: string) => {
    if (busy || !question.trim() || !requireAccount(() => void send(question))) return;
    setText("");
    const play = await ask(question, context, w.preferences?.showDemoSounds === false);
    if (play) void w.play(play);
  };
  const ideas = bpm
    ? ["Find a kick that fits my project", "Which bass suits this tempo?", "Play me a dark pad"]
    : ["Find a punchy house kick", "I'm making lo-fi, where do I start?", "Play me a dark pad"];
  return (
    <>
      <header>
        <Sparkles size={17} />
        <h2>{t("Assistant")}</h2>
        {turns.length > 0 && <IconButton label="New conversation" onClick={() => { clearChat(); field.current?.focus(); }}><SquarePen size={16} /></IconButton>}
        <IconButton label="Close" onClick={onClose}><X size={17} /></IconButton>
      </header>
      <div className="assistant-log" role="log" aria-label={t("Conversation")} ref={log} tabIndex={0}>
        {turns.length === 0 && (
          <div className="assistant-empty">
            <p>{t("Say what you are making or the sound you have in mind. I search your library and you can listen right here.")}</p>
            {ideas.map((idea) => <button key={idea} type="button" onClick={() => void send(t(idea))}>{t(idea)}</button>)}
          </div>
        )}
        {turns.map((turn) => (
          <Exchange key={turn.id} turn={turn} w={w} delivery={delivery} onDetails={onDetails} onRetry={() => { const again = takeFailed(turn.id); if (again) void send(again); }} />
        ))}
      </div>
      <form onSubmit={(e) => { e.preventDefault(); void send(text); }}>
        {known.length > 0 && <p className="assistant-known" title={known.join(", ")}>{t("Sent with your question")}: {known.join(", ")}</p>}
        <div className="assistant-field">
          <textarea ref={field} rows={1} value={text} maxLength={MAX_QUESTION} placeholder={t("Ask for a sound or a tip")} aria-label={t("Your question")}
            onChange={(e) => setText(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
                e.preventDefault();
                void send(text);
              }
            }} />
          {busy
            ? <button type="button" className="assistant-send" onClick={() => { const back = stop(); if (back && !text) setText(back); }} aria-label={t("Stop")} title={t("Stop")}><Square size={13} fill="currentColor" /></button>
            : <button type="submit" className="assistant-send" disabled={!text.trim()} aria-label={t("Send")} title={t("Send")}><ArrowUp size={18} /></button>}
        </div>
      </form>
    </>
  );
}

function Exchange({ turn, w, delivery, onDetails, onRetry }: Props & { turn: Turn; onRetry: () => void }) {
  return (
    <article className="assistant-turn">
      <p className="assistant-question">{turn.question}</p>
      {turn.error ? (
        <div className="assistant-error" role="alert">
          <span>{t(turn.error)}</span>
          <button type="button" onClick={onRetry}><RotateCcw size={13} />{t("Try again")}</button>
        </div>
      ) : turn.answer ? (
        <>
          {turn.answer.text && <p className="assistant-answer">{turn.answer.text}</p>}
          {turn.answer.found.map((found, i) => <Results key={i} found={found} w={w} delivery={delivery} onDetails={onDetails} />)}
        </>
      ) : (
        <p className="assistant-waiting"><LoaderCircle size={15} className="spin" />{t("Thinking")}</p>
      )}
    </article>
  );
}

function Results({ found, w, delivery, onDetails }: Props & { found: Found }) {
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
      <p className="assistant-filters">{labels.join(", ")}</p>
      {found.wider && <p className="assistant-note">{t("Nothing matched everything, so the search was widened.")}</p>}
      {found.samples.length ? (
        <>
          <ul>{found.samples.map((s) => <SoundLine key={s.id} s={s} w={w} delivery={delivery} onDetails={onDetails} />)}</ul>
          <button type="button" className="assistant-all" onClick={showAll}>{t("Show in the library")} ({found.total.toLocaleString()})<ArrowRight size={14} /></button>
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
