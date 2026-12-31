/** One question and its answer: what is being looked up while it works, then the words, the cards and what to ask next. */
import { useEffect, useMemo, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { ArrowRight, Check, ListChecks, LoaderCircle, RotateCcw, ShieldAlert, ShieldCheck, ThumbsDown, ThumbsUp, X } from "lucide-react";
import { IconButton } from "../../components/ui/Primitives";
import { t } from "../../lib/i18n";
import { useEffects } from "../../motion/EffectsProvider";
import type { ActionContext } from "./actions";
import { BlockCard } from "./blocks/Cards";
import { SunMark } from "./blocks/Visuals";
import { rate, setOutcome, type Block, type Step, type Turn } from "./chat";
import type { SongKeyItem, Store } from "./skills";
import { Results, type SoundProps } from "./Sounds";

/** What each skill does, as the steps name it. */
const STEP_NAMES: Record<string, string> = {
  search_sounds: "Search your library", build_kit: "Build a kit from your library", project_now: "Ask FL Studio", similar_sounds: "Find similar sounds",
  find_song: "Search Deezer", song_details: "Read the song on Deezer", song_key: "Compare the key and BPM of several sources", analyze_song: "Measure the preview", artist_info: "Read the artist on Deezer",
  similar_artists: "Find related artists", charts: "Read Deezer's chart", analyze_file: "Measure your file", key_info: "Work out the key",
  chord_info: "Work out the chord", tempo_math: "Work out the tempo", transpose: "Transpose the chords", make_chords: "Make the chords", app_help: "Read the app guide",
  note_info: "Work out the note", calculate: "Calculate", convert_units: "Convert the units", web_search: "Search the web and read the pages", read_page: "Read a page in full",
  play: "Play it", open_page: "Open the page", show_in_library: "Show it in the library",
};

function StepList({ steps }: { steps: Step[] }) {
  return (
    <ol className="assistant-steps">
      {steps.map((s, n) => (
        <li key={n} className={`is-${s.state}`}>
          <span aria-hidden="true">{s.state === "running" ? <LoaderCircle size={13} className="spin" /> : s.state === "ok" ? <Check size={13} /> : <X size={13} />}</span>
          <span>{t(STEP_NAMES[s.name] ?? s.name)}{s.detail && <q>{s.detail}</q>}{s.state === "failed" && <em>{t("no result")}</em>}</span>
        </li>
      ))}
    </ol>
  );
}

/** Seconds before the wait is counted out loud. */
const PATIENCE = 8;

/** While it works: the evening sun rises as the facts come in, and each step shows as it starts. */
function Working({ steps }: { steps: Step[] }) {
  const { level } = useEffects();
  const still = level === "off";
  const [seconds, setSeconds] = useState(0);
  useEffect(() => {
    const id = window.setInterval(() => setSeconds((n) => n + 1), 1000);
    return () => window.clearInterval(id);
  }, []);
  const running = steps.some((s) => s.state === "running");
  const stage = !steps.length ? "Thinking about what to look up" : running ? "Looking it up" : "Checking the facts and writing the answer";
  return (
    <div className="assistant-working">
      <div className="assistant-stage" role="status" aria-live="polite">
        <SunMark height={!steps.length ? 0.15 : running ? 0.55 : 1} moving={!still} />
        <AnimatePresence mode="wait" initial={false}>
          <motion.span key={stage} initial={still ? false : { opacity: 0, y: 5 }} animate={{ opacity: 1, y: 0 }} exit={still ? undefined : { opacity: 0, y: -5 }} transition={{ duration: 0.18 }}>{t(stage)}</motion.span>
        </AnimatePresence>
        {seconds >= PATIENCE && <small aria-hidden="true">{seconds} {t("s")}</small>}
      </div>
      {steps.length > 0 && <StepList steps={steps} />}
    </div>
  );
}

/** Words of a text; Thai has no spaces to split at. */
function wordsOf(text: string): string[] {
  try {
    return [...new Intl.Segmenter("th", { granularity: "word" }).segment(text)].map((s) => s.segment);
  } catch {
    return text.split(/(?<=\s)/);
  }
}

type Part = { kind: "p" | "ul" | "ol"; lines: string[]; start?: number };
/** Lines that start with a dash or a number are lists; the rest are paragraphs. */
function partsOf(text: string): Part[] {
  const out: Part[] = [];
  for (const raw of text.split("\n")) {
    const line = raw.trim();
    if (!line) continue;
    const dash = line.match(/^[-•–*]\s+(.*)$/);
    const number = line.match(/^(\d{1,2})[.)]\s+(.*)$/);
    const kind = dash ? "ul" : number ? "ol" : "p";
    const last = out.at(-1);
    const words = dash?.[1] ?? number?.[2] ?? line;
    if (kind !== "p" && last?.kind === kind) last.lines.push(words);
    else out.push({ kind, lines: [words], start: number ? Number(number[1]) : undefined });
  }
  return out;
}

/** The longest an answer takes to appear, and the time per word before that. */
const WRITING_MS = 1500;
const WORD_MS = 26;

/** The answer writes itself in once, in the place it will stay; screen readers get it whole. */
function AnswerText({ text, live }: { text: string; live: boolean }) {
  const { level } = useEffects();
  const parts = useMemo(() => partsOf(text), [text]);
  const total = useMemo(() => wordsOf(text).length, [text]);
  const [writing, setWriting] = useState(live && level !== "off");
  const pace = Math.min(WORD_MS, WRITING_MS / total);
  useEffect(() => {
    if (!writing) return;
    const id = window.setTimeout(() => setWriting(false), total * pace + 260);
    return () => window.clearTimeout(id);
  }, [writing, total, pace]);
  let at = 0;
  const show = (line: string) => (writing ? wordsOf(line).map((word, n) => <span key={n} className="assistant-word" style={{ animationDelay: `${Math.round(at++ * pace)}ms` }}>{word}</span>) : line);
  return (
    <div className="assistant-answer">
      {parts.map(({ kind, lines, start }, n) => kind === "p" ? <p key={n}>{show(lines[0]!)}</p> : kind === "ul"
        ? <ul key={n}>{lines.map((l, m) => <li key={m}>{show(l)}</li>)}</ul>
        : <ol key={n} start={start}>{lines.map((l, m) => <li key={m}>{show(l)}</li>)}</ol>)}
    </div>
  );
}

/** The key card lists its pages with their links; the sources need not list them again. */
function withoutRepeats(blocks: Block[], store: Store): Block[] {
  const listed = new Set(blocks.filter((b) => b.type === "songkey").flatMap((b) => (store.items.get(b.ref ?? "") as SongKeyItem | undefined)?.sources.map((s) => s.ref) ?? []));
  return listed.size ? blocks.map((b) => (b.type === "sources" && b.refs ? { ...b, refs: b.refs.filter((r) => !listed.has(r)) } : b)) : blocks;
}

/** Answers already written in: closing and opening the panel does not write them again. */
const written = new Set<number>();

interface Props extends SoundProps {
  turn: Turn;
  ctx: ActionContext;
  onRetry: () => void;
  onAsk: (question: string) => void;
}

export function Exchange({ turn, w, delivery, onDetails, onRetry, ctx, onAsk }: Props) {
  const { answer, steps } = turn;
  const [live] = useState(() => !written.has(turn.id));
  useEffect(() => {
    if (answer) written.add(turn.id);
  }, [answer, turn.id]);
  return (
    <article className="assistant-turn">
      <p className="assistant-question">{turn.question.replace(/\s*\[file:\d+\]$/, "")}</p>
      {!answer && !turn.error && <Working steps={steps} />}
      {turn.error && (
        <div className="assistant-error" role="alert">
          <span>{t(turn.error)}</span>
          <button type="button" onClick={onRetry}><RotateCcw size={13} />{t("Try again")}</button>
        </div>
      )}
      {answer && (
        <>
          {answer.text && <AnswerText text={answer.text} live={live && turn.live === true} />}
          {answer.checked === "cut" && <p className="assistant-checked"><ShieldCheck size={13} aria-hidden="true" />{t("A claim the results did not show was taken out.")}</p>}
          {answer.verified?.ok === true && <p className="assistant-checked is-ok"><ShieldCheck size={13} aria-hidden="true" />{t("A second AI checked this answer against the sources.")}</p>}
          {answer.verified?.ok === false && <p className="assistant-checked is-warn" role="note"><ShieldAlert size={13} aria-hidden="true" /><span>{t("A second check found a problem")}: {answer.verified.problem ?? ""}</span></p>}
          {withoutRepeats(answer.blocks, ctx.store).map((block, i) => (
            <BlockCard key={i} block={block} store={ctx.store} w={w} ctx={ctx} i={i} onOutcome={(outcome) => setOutcome(turn.id, i, outcome)}
              renderSounds={(found) => <Results found={found} w={w} delivery={delivery} onDetails={onDetails} />} />
          ))}
          {answer.found.map((found, i) => <Results key={`f${i}`} found={found} w={w} delivery={delivery} onDetails={onDetails} />)}
          {steps.length > 0 && (
            <details className="assistant-how">
              <summary><ListChecks size={14} aria-hidden="true" />{t("What the assistant did")} ({steps.length})</summary>
              <StepList steps={steps} />
            </details>
          )}
          <div className="assistant-after">
            {answer.followUps.map((q) => <button key={q} type="button" className="assistant-follow" onClick={() => onAsk(q)}>{q}<ArrowRight size={13} aria-hidden="true" /></button>)}
            <span className="assistant-rate" role="group" aria-label={t("Was this helpful?")}>
              <IconButton label="Helpful" aria-pressed={turn.rating === "up"} disabled={!!turn.rating} onClick={() => void rate(turn.id, "up")}><ThumbsUp size={14} /></IconButton>
              <IconButton label="Not helpful" aria-pressed={turn.rating === "down"} disabled={!!turn.rating} onClick={() => void rate(turn.id, "down")}><ThumbsDown size={14} /></IconButton>
            </span>
          </div>
        </>
      )}
    </article>
  );
}
