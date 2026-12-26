// The conversation with the assistant. The server answers with a short text and
// searches; the searches run here, on the user's own library, so every sound
// shown exists. Kept in memory only: closing the app forgets it.
import { useSyncExternalStore } from "react";
import { call, errorMessage, remote } from "../../lib/api";
import { chips, toQuery, type AiFilters } from "../../lib/search/aiSearch";
import type { Query, Sample, SearchResult } from "../../lib/types";

export type ChatFilters = AiFilters & { kind: string | null };
export interface Found {
  title: string;
  /** The filters that gave these results, which may be fewer than were asked for. */
  filters: ChatFilters;
  wider: boolean;
  samples: Sample[];
  total: number;
}
export interface Answer {
  text: string;
  found: Found[];
}
export interface Turn {
  id: number;
  question: string;
  answer?: Answer;
  error?: string;
}
export interface ChatContext {
  projectBpm?: number;
  projectKey?: string;
  sound?: string;
}
interface Reply {
  reply: string;
  play: boolean;
  searches: { title: string; filters: ChatFilters }[];
}

/** Limits the server also holds. */
export const MAX_QUESTION = 600;
const MAX_NOTE = 1500;
const PAST_TURNS = 5;
/** Sounds shown per search; the rest are one click away in the library. */
const SHOWN = 4;

interface ChatState {
  turns: Turn[];
  busy: boolean;
}
let state: ChatState = { turns: [], busy: false };
let request = 0;
let nextId = 0;
const listeners = new Set<() => void>();

function set(next: Partial<ChatState>) {
  state = { ...state, ...next };
  listeners.forEach((listener) => listener());
}
const patch = (id: number, next: Partial<Turn>) => set({ turns: state.turns.map((turn) => (turn.id === id ? { ...turn, ...next } : turn)) });

export function useChat(): ChatState {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => state,
  );
}

export const searchQuery = (f: ChatFilters): Partial<Query> => ({ ...toQuery(f), kind: f.kind ?? undefined, text: f.text });

/** What a search looked for, in the words of the filter chips. */
export const filterLabels = (f: ChatFilters): string[] => [...chips(f).map((chip) => chip.label), ...(f.kind ? [f.kind] : []), ...(f.text ? [`“${f.text}”`] : [])];

/** The search as asked, then with one more condition dropped each time, least telling first. */
function attempts(f: ChatFilters): ChatFilters[] {
  const out = [f];
  const drop = (next: Partial<ChatFilters>) => {
    const last = out[out.length - 1]!;
    const wider = { ...last, ...next };
    if (JSON.stringify(wider) !== JSON.stringify(last) && filterLabels(wider).length) out.push(wider);
  };
  drop({ text: "" });
  drop({ key: null });
  drop({ bpmMin: null, bpmMax: null });
  drop({ kind: null });
  // What the sound is stays; a genre alone is all there is to go by.
  if (f.types.length || f.instruments.length) drop({ genres: [] });
  return out;
}

export async function runSearch(title: string, asked: ChatFilters, hideDemo = false): Promise<Found> {
  for (const filters of attempts(asked)) {
    const result = await call<SearchResult>("library_search", { query: { ...searchQuery(filters), hideDemo, offset: 0, limit: SHOWN } });
    if (result.total > 0) return { title, filters, wider: filters !== asked, samples: result.samples, total: result.total };
  }
  return { title, filters: asked, wider: false, samples: [], total: 0 };
}

/** An earlier answer as the model sees it: its words, and what its searches found. */
function remembered({ text, found }: Answer) {
  const notes = found.map((f) => `[${f.title}: ${filterLabels(f.filters).join(", ")}; ${f.total} found]`);
  return [text, ...notes].filter(Boolean).join("\n").slice(0, MAX_NOTE);
}

/** Ask, with the answered turns before it. Resolves to the sound to play, when the user asked to hear one. */
export async function ask(text: string, context: ChatContext, hideDemo = false): Promise<Sample | undefined> {
  const question = text.trim().slice(0, MAX_QUESTION);
  if (!question || state.busy) return;
  const past = state.turns.filter((turn) => turn.answer).slice(-PAST_TURNS);
  const id = ++nextId;
  const mine = ++request;
  set({ busy: true, turns: [...state.turns, { id, question }] });
  try {
    const reply = await remote<Reply>("POST", "/v1/ai/chat", {
      messages: [
        ...past.flatMap((turn) => [
          { role: "user", content: turn.question },
          { role: "assistant", content: remembered(turn.answer!) },
        ]),
        { role: "user", content: question },
      ],
      context,
    });
    if (mine !== request) return;
    const found = await Promise.all(reply.searches.map((s) => runSearch(s.title, s.filters, hideDemo)));
    if (mine !== request) return;
    patch(id, { answer: { text: reply.reply, found } });
    return reply.play ? found.find((f) => f.samples.length)?.samples[0] : undefined;
  } catch (e) {
    if (mine === request) patch(id, { error: errorMessage(e) });
  } finally {
    if (mine === request) set({ busy: false });
  }
}

/** Stop waiting; the unanswered question goes back to the person who wrote it. */
export function stop(): string | undefined {
  if (!state.busy) return;
  request++;
  const last = state.turns.at(-1);
  set({ busy: false, turns: state.turns.slice(0, -1) });
  return last?.question;
}

/** Take a failed question out, to ask it again. */
export function takeFailed(id: number): string | undefined {
  const turn = state.turns.find((t) => t.id === id && t.error);
  if (turn) set({ turns: state.turns.filter((t) => t !== turn) });
  return turn?.question;
}

export function clearChat() {
  request++;
  set({ busy: false, turns: [] });
}
