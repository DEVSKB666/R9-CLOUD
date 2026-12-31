// The conversation with the assistant. The server answers with a short text and
// either asks for skills or points at their results; the skills run here (see
// skills.ts), so every sound, song and number shown is real. Conversations are
// kept on this computer only (assistant_history), per account.
import { useSyncExternalStore } from "react";
import { call, errorMessage, remote } from "../../lib/api";
import { t } from "../../lib/i18n";
import { siteOf } from "../../lib/music/songKey";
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
  /** Several results in one card: single sounds, or the pages an answer rests on. */
  refs?: string[];
  label?: string;
  call?: SkillCall;
  /** What came of pressing the button, kept with the conversation. */
  outcome?: Outcome;
}
export interface Outcome {
  status: "busy" | "done" | "error";
  note?: string;
  /** Pictures made, by the names they are kept under on this computer. */
  pictures?: string[];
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
  state: "running" | "ok" | "failed";
  /** What was looked for. */
  detail?: string;
}
export interface Turn {
  id: number;
  question: string;
  answer?: Answer;
  error?: string;
  /** Skills run while answering, shown from the moment they start. */
  steps: Step[];
  rating?: "up" | "down";
  /** Answered just now, not opened from the history: the answer writes itself in once. */
  live?: boolean;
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
/** The question being answered. */
let current = 0;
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
const turnOf = (id: number) => state.turns.find((turn) => turn.id === id);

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

/** An earlier answer as the model sees it: its words, what it showed and what the user did with it. */
function remembered({ text, found, blocks }: Answer) {
  const notes = [
    ...found.map((f) => `[${f.title}: ${filterLabels(f.filters).join(", ")}; ${f.total} found]`),
    ...blocks.filter((b) => b.ref || (b.refs && b.type !== "sources")).map((b) => `[showed ${b.type} ${b.ref ?? b.refs!.join(", ")}]`),
    ...blocks.filter((b) => b.call).map((b) => `[offered ${b.call!.name}: ${b.outcome?.status === "done" ? "the user pressed it and it was done" : "not pressed yet"}]`),
  ];
  return [text, ...notes].filter(Boolean).join("\n").slice(0, MAX_NOTE);
}

/**
 * What the last answers showed, newest first, as "ref = name": "download it"
 * has to point at something. Names of the user's own files stay here.
 */
function shownBefore(past: Turn[], files: Map<string, string>): string[] {
  const out = new Map<string, string>();
  const add = (ref: unknown, ...names: unknown[]) => {
    const name = names.filter((n) => typeof n === "string" && n).join(", ");
    if (typeof ref === "string" && name && !out.has(ref)) out.set(ref, name);
  };
  const sound = (s: Sample | undefined) => s && add(`sound:${s.id}`, s.source === "cloud" ? s.name : "a sound of their own");
  const song = (s: { ref?: string; title?: string; artist?: string } | undefined) => s && add(s.ref, s.title, s.artist);
  type Item = Partial<Found> & { ref?: string; title?: string; artist?: string; name?: string; song?: unknown; file?: string; slots?: { samples: Sample[] }[]; progression?: { key: string; style: string; symbols: string[] }; chords?: string[] };
  for (const turn of past.slice(-3).reverse())
    for (const ref of turn.answer!.blocks.flatMap((b) => [b.ref, ...(b.refs ?? [])])) {
      if (!ref) continue;
      const item = store.items.get(ref) as Item | Item[] | undefined;
      const kind = ref.split(":")[0];
      if (kind === "sound") sound(store.sounds.get(ref));
      else if (Array.isArray(item)) item.slice(0, 8).forEach((x) => (kind === "songs" ? song(x) : add(x.ref, x.name)));
      else if (!item) continue;
      else if (kind === "song") song({ ...item, ref });
      else if (kind === "songkey") song(item.song as Item);
      else if (kind === "analysis") add(item.song ?? item.file, item.song ? (store.items.get(String(item.song)) as Item | undefined)?.title : "an audio file they dropped");
      else if (kind === "artist") add(ref, item.name);
      else if (kind === "page") add(ref, item.title);
      else if (kind === "chords") add(ref, item.progression ? `${item.progression.key} ${item.progression.style}: ${item.progression.symbols.join(" ")}` : item.chords?.join(" "));
      else if (item.samples) {
        add(ref, `the search ${item.title}`);
        item.samples.slice(0, 4).forEach(sound);
      } else item.slots?.forEach((slot) => sound(slot.samples[0]));
    }
  for (const ref of files.keys()) add(ref, "an audio file they dropped");
  return [...out].slice(0, 30).map(([ref, name]) => `${ref} = ${name.slice(0, 80)}`);
}

/** What a skill was asked to look at, for the list of steps. */
function detailOf({ name, args }: SkillCall): string | undefined {
  const text = (v: unknown) => (typeof v === "string" ? v : typeof v === "number" ? String(v) : "");
  const item = (v: unknown) => store.items.get(text(v)) as { title?: string; name?: string; url?: string } | undefined;
  const said = () => {
    switch (name) {
      case "web_search": case "find_song": case "artist_info": return text(args.query);
      case "read_page": return siteOf(item(args.page)?.url ?? "");
      case "song_details": case "song_key": case "analyze_song": return item(args.song)?.title;
      case "similar_artists": return item(args.artist)?.name;
      case "search_sounds": return text(args.title) || text(args.text);
      case "build_kit": return [text(args.genre), args.bpm && `${text(args.bpm)} BPM`, text(args.key)].filter(Boolean).join(" ");
      case "key_info": case "make_chords": return text(args.key);
      case "chord_info": return text(args.chord);
      case "tempo_math": return args.bpm ? `${text(args.bpm)} BPM` : "";
      case "note_info": return text(args.note) || `${text(args.hz)} Hz`;
      case "calculate": return text(args.expression);
      case "convert_units": return `${text(args.value)} ${text(args.from)} → ${text(args.to)}`;
      default: return "";
    }
  };
  return said()?.slice(0, 90) || undefined;
}

interface Round {
  calls: SkillCall[];
  results: SkillResult[];
}
type AskEnv = Omit<SkillEnv, "store" | "files"> & { images?: boolean };
/** Results gathered for questions that failed, so asking again does not start over. */
const unfinished = new Map<number, Round[]>();

/** Ask, with the answered turns before it. Resolves to the sound to play, when a server without protocol 2 says so. */
export async function ask(text: string, context: ChatContext, env: AskEnv): Promise<Sample | undefined> {
  const question = text.trim().slice(0, MAX_QUESTION);
  if (!question || state.busy) return;
  const id = ++nextId;
  set({ busy: true, turns: [...state.turns, { id, question, steps: [] }] });
  return answer(id, question, context, env, []);
}

/** Ask a failed question again, from the results it already had. */
export async function retry(id: number, context: ChatContext, env: AskEnv): Promise<Sample | undefined> {
  const turn = turnOf(id);
  if (!turn?.error || state.busy) return;
  const rounds = unfinished.get(id) ?? [];
  set({ busy: true });
  patch(id, { error: undefined, steps: rounds.length ? turn.steps.filter((s) => s.state !== "running") : [] });
  return answer(id, turn.question, context, env, rounds);
}

async function answer(id: number, question: string, context: ChatContext, env: AskEnv, rounds: Round[]): Promise<Sample | undefined> {
  const mine = ++request;
  current = id;
  const before = rounds.length;
  unfinished.delete(id);
  const past = state.turns.slice(0, state.turns.findIndex((turn) => turn.id === id)).filter((turn) => turn.answer).slice(-PAST_TURNS);
  const messages = [
    ...past.flatMap((turn) => [
      { role: "user", content: turn.question },
      { role: "assistant", content: remembered(turn.answer!) },
    ]),
    { role: "user", content: question },
  ];
  const files = new Map(state.files);
  const skillEnv: SkillEnv = { ...env, store, files };
  const earlier = shownBefore(past, files);
  const body = { messages, context: { ...context, earlier: earlier.length ? earlier : undefined }, protocol: 2, skills: offeredSkills(env.web === true, env.images === true) };
  try {
    for (;;) {
      const reply = await remote<Reply>("POST", "/v1/ai/chat", { ...body, toolRounds: rounds });
      if (mine !== request) return;
      if (reply.skills?.length && rounds.length < MAX_ROUNDS) {
        const calls = reply.skills;
        const done = turnOf(id)?.steps ?? [];
        patch(id, { steps: [...done, ...calls.map((c): Step => ({ name: c.name, state: "running", detail: detailOf(c) }))] });
        // The skills of one round do not wait for each other.
        const results = await Promise.all(
          calls.map(async (c, n) => {
            const result = await runSkill(c, skillEnv);
            if (mine === request) patch(id, { steps: (turnOf(id)?.steps ?? []).map((s, at): Step => (at === done.length + n ? { ...s, state: result.ok ? "ok" : "failed" } : s)) });
            return result;
          }),
        );
        if (mine !== request) return;
        rounds = [...rounds, { calls, results }];
        continue;
      }
      if (reply.say !== undefined || reply.blocks || reply.skills) {
        const blocks = reply.blocks ?? [];
        // Skills asked for after the last round have nothing left to run: say so rather than show nothing.
        const text = reply.say || (blocks.length ? "" : t("I could not find that in the results, so I will not guess."));
        patch(id, { live: true, answer: { text, blocks, followUps: reply.followUps ?? [], checked: reply.checked, verified: reply.verified ?? null, found: [] } });
        void save();
        return;
      }
      // A server without protocol 2: the first assistant's answer.
      const found = await Promise.all((reply.searches ?? []).map((s) => runSearch(s.title, s.filters, env.hideDemo)));
      if (mine !== request) return;
      patch(id, { live: true, answer: { text: reply.reply ?? "", blocks: [], followUps: [], found } });
      void save();
      return reply.play ? found.find((f) => f.samples.length)?.samples[0] : undefined;
    }
  } catch (e) {
    if (mine !== request) return;
    // Failing twice at the same place: the next try starts from nothing.
    if (rounds.length > before || !before) unfinished.set(id, rounds);
    patch(id, { error: errorMessage(e) });
  } finally {
    if (mine === request) set({ busy: false });
  }
}

/** Stop waiting; the unanswered question goes back to the person who wrote it. */
export function stop(): string | undefined {
  if (!state.busy) return;
  request++;
  const turn = turnOf(current);
  set({ busy: false, turns: state.turns.filter((other) => other !== turn) });
  return turn?.question;
}

// ------------------------------------------------------- buttons and pictures

/** What came of an action's button, kept on its block. */
export function setOutcome(id: number, at: number, outcome: Outcome) {
  const turn = turnOf(id);
  if (!turn?.answer) return;
  patch(id, { answer: { ...turn.answer, blocks: turn.answer.blocks.map((b, n) => (n === at ? { ...b, outcome } : b)) } });
  if (outcome.status === "done") void save();
}

/** Pictures of this conversation by name. The files are the lasting copy; the history holds only the names. */
const pictures = new Map<string, string>();

/** Keep a picture with this conversation. If the disk refuses, it still shows until the conversation closes. */
export async function keepPicture(src: string): Promise<string> {
  const name = `${state.id}-${Date.now().toString(36)}${pictures.size}`;
  pictures.set(name, src);
  await call("assistant_picture_keep", { account, name, src }).catch(() => {});
  return name;
}

export async function openPicture(name: string): Promise<string> {
  const here = pictures.get(name);
  if (here) return here;
  const src = await call<string>("assistant_picture_open", { account, name });
  pictures.set(name, src);
  return src;
}

export function clearChat() {
  request++;
  store = newStore();
  unfinished.clear();
  pictures.clear();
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
    turns: turns.map(({ question, answer, rating, steps }) => ({
      question,
      answer: answer && { ...answer, blocks: answer.blocks.map((b) => (b.outcome?.status === "done" ? b : { ...b, outcome: undefined })), found: answer.found.map((f) => ({ ...f, samples: f.samples.map((s) => s.id) })) },
      rating,
      steps,
    })),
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
  const saved = await call<{ id: string; turns: { question: string; answer?: Answer; rating?: Turn["rating"]; steps?: Step[] }[]; items: [string, unknown][]; sounds: string[] }>("assistant_history_open", { account, id });
  const samples = saved.sounds.length ? await call<Sample[]>("samples_by_ids", { ids: saved.sounds }).catch(() => [] as Sample[]) : [];
  const byId = new Map(samples.map((s) => [s.id, s]));
  request++;
  store = newStore();
  unfinished.clear();
  pictures.clear();
  for (const s of samples) store.sounds.set(`sound:${s.id}`, s);
  const revive = (v: unknown): unknown => JSON.parse(JSON.stringify(v), (key, value) => (key === "samples" && Array.isArray(value) ? value.map((x) => (typeof x === "string" ? byId.get(x) : x)).filter(Boolean) : value));
  for (const [ref, v] of saved.items) store.items.set(ref, revive(v));
  set({
    busy: false,
    id: saved.id,
    files: [],
    turns: saved.turns.map((turn) => ({ id: ++nextId, question: turn.question, steps: turn.steps ?? [], rating: turn.rating, answer: turn.answer && (revive(turn.answer) as Answer) })),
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
