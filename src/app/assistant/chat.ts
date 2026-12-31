// The conversation with the assistant. The server answers with a short text and
// either asks for skills or points at their results; the skills run here (see
// skills.ts), so every sound, song and number shown is real. Conversations are
// kept on this computer only (assistant_history), per account.
import { useSyncExternalStore } from "react";
import { call, errorMessage, remote } from "../../lib/api";
import { chips, toQuery, type AiFilters } from "../../lib/search/aiSearch";
import type { Query, Sample, SearchResult } from "../../lib/types";
import { newStore, offeredSkills, runSkill, type SkillCall, type SkillEnv, type SkillResult, type Store } from "./skills";

export type ChatFilters = AiFilters & { kind: string | null };
export interface Found {
  title: string;
  /** The filters that gave these results, which may be fewer than were asked for. */
  filters: ChatFilters;
  wider: boolean;
  samples: Sample[];
  total: number;
}
export interface Block {
  type: string;
  ref?: string;
  label?: string;
  call?: SkillCall;
}
export interface Answer {
  text: string;
  blocks: Block[];
  followUps: string[];
  /** "fixed" or "cut": the server took out claims the results did not show. */
  checked?: string;
  /** A second model read the answer against the results. */
  verified?: { ok: boolean; problem?: string | null } | null;
  /** First-protocol answers: searches shown under the text. */
  found: Found[];
}
export interface Step {
  name: string;
  ok: boolean;
}
export interface Turn {
  id: number;
  question: string;
  answer?: Answer;
  error?: string;
  /** Skills run while answering, shown as they finish. */
  steps: Step[];
  rating?: "up" | "down";
}
export interface ChatContext {
  projectBpm?: number;
  projectKey?: string;
  sound?: string;
}
interface Reply {
  reply?: string;
  play?: boolean;
  searches?: { title: string; filters: ChatFilters }[];
  skills?: SkillCall[];
  say?: string;
  blocks?: Block[];
  followUps?: string[];
  checked?: string;
  verified?: Answer["verified"];
}

/** Limits the server also holds. */
export const MAX_QUESTION = 600;
const MAX_NOTE = 1500;
const PAST_TURNS = 5;
const MAX_ROUNDS = 4;
/** Sounds shown per search; the rest are one click away in the library. */
const SHOWN = 4;

interface ChatState {
  turns: Turn[];
  busy: boolean;
  open: boolean;
  wide: boolean;
  /** The conversation's id in the history; a new one starts empty. */
  id: string;
  /** Files dropped on the panel: ref → path on this computer. */
  files: [string, string][];
}
const WIDE_KEY = "r9.assistantWide";
let state: ChatState = { turns: [], busy: false, open: false, wide: readWide(), id: newId(), files: [] };
let store: Store = newStore();
let request = 0;
let nextId = 0;
const listeners = new Set<() => void>();

function readWide() {
  try {
    return localStorage.getItem(WIDE_KEY) === "1";
  } catch {
    return false;
  }
}
function newId() {
  return `c${Date.now().toString(36)}${Math.random().toString(36).slice(2, 7)}`;
}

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

/** What the blocks of this conversation point at. */
export const chatStore = () => store;

export function setOpen(open: boolean) {
  set({ open });
}
export const toggleOpen = () => set({ open: !state.open });
export function setWide(wide: boolean) {
  set({ wide });
  try {
    localStorage.setItem(WIDE_KEY, wide ? "1" : "0");
  } catch {
    /* storage unavailable */
  }
}

/** Questions asked from elsewhere in the app (the sound menu) wait here for the panel. */
let queued: string | null = null;
export function askLater(question: string) {
  queued = question;
  set({ open: true });
}
export function takeQueued() {
  const q = queued;
  queued = null;
  return q;
}

/** A file dropped on the panel; returns its ref. */
export function addFile(path: string): string {
  const ref = `file:${state.files.length + 1}`;
  set({ files: [...state.files, [ref, path]] });
  return ref;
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

/** An earlier answer as the model sees it: its words, and what it showed. */
function remembered({ text, found, blocks }: Answer) {
  const notes = [
    ...found.map((f) => `[${f.title}: ${filterLabels(f.filters).join(", ")}; ${f.total} found]`),
    ...blocks.filter((b) => b.ref).map((b) => `[showed ${b.type} ${b.ref}]`),
  ];
  return [text, ...notes].filter(Boolean).join("\n").slice(0, MAX_NOTE);
}

interface Round {
  calls: SkillCall[];
  results: SkillResult[];
}

/** Ask, with the answered turns before it. Resolves to the sound to play, when the user asked to hear one. */
export async function ask(text: string, context: ChatContext, env: Omit<SkillEnv, "store" | "files"> & { web?: boolean; images?: boolean }): Promise<Sample | undefined> {
  const question = text.trim().slice(0, MAX_QUESTION);
  if (!question || state.busy) return;
  const past = state.turns.filter((turn) => turn.answer).slice(-PAST_TURNS);
  const id = ++nextId;
  const mine = ++request;
  set({ busy: true, turns: [...state.turns, { id, question, steps: [] }] });
  const messages = [
    ...past.flatMap((turn) => [
      { role: "user", content: turn.question },
      { role: "assistant", content: remembered(turn.answer!) },
    ]),
    { role: "user", content: question },
  ];
  const skillEnv: SkillEnv = { ...env, store, files: new Map(state.files) };
  const rounds: Round[] = [];
  try {
    for (;;) {
      const reply = await remote<Reply>("POST", "/v1/ai/chat", { messages, context, protocol: 2, skills: offeredSkills(env.web === true, env.images === true), toolRounds: rounds });
      if (mine !== request) return;
      if (reply.skills?.length && rounds.length < MAX_ROUNDS) {
        const calls = reply.skills;
        const results: SkillResult[] = [];
        for (const c of calls) {
          const result = await runSkill(c, skillEnv);
          if (mine !== request) return;
          results.push(result);
          const turn = state.turns.find((t) => t.id === id);
          patch(id, { steps: [...(turn?.steps ?? []), { name: c.name, ok: result.ok }] });
        }
        rounds.push({ calls, results });
        continue;
      }
      if (reply.say !== undefined || reply.blocks || reply.skills) {
        // Skills asked for after the last round have nothing left to run: say so rather than show nothing.
        const text = reply.say ?? (reply.skills ? "I could not find that in the results, so I will not guess." : "");
        const answer: Answer = { text, blocks: reply.blocks ?? [], followUps: reply.followUps ?? [], checked: reply.checked, verified: reply.verified ?? null, found: [] };
        patch(id, { answer });
        void save();
        const play = answer.blocks.find((b) => b.type === "sounds" || b.type === "kit");
        return play && /เปิด|เล่น|ฟัง|play|listen/i.test(question) ? firstSound(play.ref) : undefined;
      }
      // A server without protocol 2: the first assistant's answer.
      const found = await Promise.all((reply.searches ?? []).map((s) => runSearch(s.title, s.filters, env.hideDemo)));
      if (mine !== request) return;
      patch(id, { answer: { text: reply.reply ?? "", blocks: [], followUps: [], found } });
      void save();
      return reply.play ? found.find((f) => f.samples.length)?.samples[0] : undefined;
    }
  } catch (e) {
    if (mine === request) patch(id, { error: errorMessage(e) });
  } finally {
    if (mine === request) set({ busy: false });
  }
}

function firstSound(ref: string | undefined): Sample | undefined {
  const item = ref ? (store.items.get(ref) as { samples?: Sample[]; slots?: { samples: Sample[] }[] } | undefined) : undefined;
  return item?.samples?.[0] ?? item?.slots?.find((s) => s.samples.length)?.samples[0];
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
  store = newStore();
  set({ busy: false, turns: [], id: newId(), files: [] });
}

// ------------------------------------------------------------------ history

let account = "guest";
/** The account the history belongs to; another account starts a new conversation. */
export function setAccount(next: string | undefined) {
  const safe = (next ?? "guest").replace(/[^A-Za-z0-9._-]/g, "_").slice(0, 80) || "guest";
  if (safe === account) return;
  account = safe;
  clearChat();
}

export interface HistoryItem {
  id: string;
  title: string;
  updated: number;
  turns: number;
}

/** Saved conversations keep the words and what was shown, not the sounds' audio. */
async function save() {
  const turns = state.turns.filter((t) => t.answer);
  if (!turns.length) return;
  const conversation = {
    id: state.id,
    title: turns[0]!.question.slice(0, 80),
    updated: Date.now(),
    turns: turns.map(({ question, answer, rating }) => ({ question, answer: answer && { ...answer, found: answer.found.map((f) => ({ ...f, samples: f.samples.map((s) => s.id) })) }, rating })),
    items: [...store.items].filter(([ref]) => !ref.startsWith("sound:")).map(([ref, v]) => [ref, strip(v)]),
    sounds: [...store.sounds.keys()].map((ref) => ref.slice(6)),
  };
  await call("assistant_history_save", { account, conversation }).catch(() => {});
}

/** Sounds are saved by id only; they come back from the library when opened. */
function strip(v: unknown): unknown {
  return JSON.parse(JSON.stringify(v, (key, value) => (key === "samples" && Array.isArray(value) ? value.map((s: Sample) => (s && typeof s === "object" ? s.id : s)) : key === "result" ? undefined : value)));
}

export const listHistory = () => call<HistoryItem[]>("assistant_history_list", { account }).catch(() => [] as HistoryItem[]);

export async function openHistory(id: string) {
  const saved = await call<{ id: string; turns: { question: string; answer?: Answer; rating?: Turn["rating"] }[]; items: [string, unknown][]; sounds: string[] }>("assistant_history_open", { account, id });
  const samples = saved.sounds.length ? await call<Sample[]>("samples_by_ids", { ids: saved.sounds }).catch(() => [] as Sample[]) : [];
  const byId = new Map(samples.map((s) => [s.id, s]));
  request++;
  store = newStore();
  for (const s of samples) store.sounds.set(`sound:${s.id}`, s);
  const revive = (v: unknown): unknown => JSON.parse(JSON.stringify(v), (key, value) => (key === "samples" && Array.isArray(value) ? value.map((x) => (typeof x === "string" ? byId.get(x) : x)).filter(Boolean) : value));
  for (const [ref, v] of saved.items) store.items.set(ref, revive(v));
  set({
    busy: false,
    id: saved.id,
    files: [],
    turns: saved.turns.map((t) => ({ id: ++nextId, question: t.question, steps: [], rating: t.rating, answer: t.answer && (revive(t.answer) as Answer) })),
  });
}

export async function deleteHistory(id: string) {
  await call("assistant_history_delete", { account, id });
  if (id === state.id) clearChat();
}
export const clearHistory = () => call("assistant_history_clear", { account }).then(() => clearChat());

// ------------------------------------------------------------------- rating

/** Thumbs up or down: only the rating and the skills used are sent, never the words. */
export async function rate(id: number, rating: "up" | "down") {
  const turn = state.turns.find((t) => t.id === id);
  if (!turn?.answer || turn.rating) return;
  patch(id, { rating });
  void save();
  const skills = [...new Set(turn.steps.map((s) => s.name))].slice(0, 12);
  await remote("POST", "/v1/ai/chat/feedback", { rating, skills, checked: turn.answer.checked ?? "ok" }).catch(() => {});
}
