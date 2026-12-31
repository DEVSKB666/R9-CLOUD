/**
 * The assistant's skills, run in the app. Each returns real data and the refs
 * the answer may point at; nothing here makes up a value. Skills that change
 * something (`confirm`) do not run here: the answer offers them as a button,
 * and `runAction` runs one when the user presses it.
 */
import { call, errorMessage, remote } from "../../lib/api";
import { convertUnits, evaluate, formatNumber } from "../../lib/calc";
import { currentLanguage } from "../../lib/i18n";
import { noteByHz, noteByName } from "../../lib/music/note";
import { makeProgression, styleFor, type Progression } from "../../lib/music/progression";
import { readClaim, weighBpm, weighKey, type BpmVerdict, type KeyVerdict, type Sure } from "../../lib/music/songKey";
import {
  camelot,
  camelotLabel,
  chordFacts,
  compatibleKeys,
  delayTable,
  diatonicChords,
  keyLabel,
  parallelKey,
  parseMusicKey,
  relativeKey,
  scaleNotes,
  semitonesBetween,
  stretch,
  tempoFacts,
  transposeChord,
  validBpm,
} from "../../lib/music/theory";
import type { Page, Query, Sample, SearchResult } from "../../lib/types";
import { attempts as kitAttempts, SLOTS } from "../../pages/studio/kit";
import { tempoLabel, usable, type MatchState } from "../../pages/library/matchState";
import { GUIDE_IDS, guideTopic } from "./guide";
import { runSearch, type ChatFilters, type Found } from "./chat";
import { playSong } from "./songPlayer";

export type Effect = "read" | "show" | "confirm";
export interface SkillCall {
  name: string;
  args: Record<string, unknown>;
  effect: Effect;
}
/** What a skill gives back. `data` is what the model reads and the cards draw. */
export interface SkillResult {
  ok: boolean;
  error?: string;
  refs?: string[];
  data?: Record<string, unknown>;
}

/** Everything a result pointed at, kept by ref so cards and actions can find it. */
export interface Store {
  sounds: Map<string, Sample>;
  items: Map<string, unknown>;
}
export const newStore = (): Store => ({ sounds: new Map(), items: new Map() });

export interface SkillEnv {
  hideDemo: boolean;
  project: MatchState["project"];
  /** Files the user dropped on the panel in this conversation, by ref. */
  files: Map<string, string>;
  store: Store;
  /** Whether the server lets this account search the web. */
  web?: boolean;
  /** What the skills that show something do in the app. */
  show: ShowActions;
}
export interface ShowActions {
  play: (s: Sample) => void;
  page: (page: Page) => void;
  library: (found: Found) => void;
}

/** The skills this version of the app runs; the server offers only these. */
export const SKILL_NAMES = [
  "search_sounds", "project_now", "build_kit", "similar_sounds",
  "find_song", "song_details", "song_key", "analyze_song", "artist_info", "similar_artists", "charts",
  "analyze_file", "key_info", "chord_info", "tempo_math", "transpose", "make_chords", "note_info",
  "calculate", "convert_units", "app_help",
  "play", "open_page", "show_in_library",
  "favorite", "prepare_sound", "download_song", "send_chords_to_fl", "split_stems",
];
/** Skills that need the server to allow the web or pictures. */
export const WEB_SKILLS = ["web_search", "read_page"];
export const IMAGE_SKILLS = ["make_image"];
/** What this app can run, given what the server allows. */
export const offeredSkills = (web: boolean, images: boolean) => [...SKILL_NAMES, ...(web ? WEB_SKILLS : []), ...(images ? IMAGE_SKILLS : [])];

const str = (v: unknown) => (typeof v === "string" ? v : "");
const num = (v: unknown) => (typeof v === "number" && Number.isFinite(v) ? v : undefined);
const fail = (error: string): SkillResult => ({ ok: false, error });

/** A sound as the model sees it: no file names of the user's own files. */
function soundFact(s: Sample) {
  const own = s.source !== "cloud";
  return { ref: `sound:${s.id}`, name: own ? "(your own file)" : s.name, pack: own ? "" : s.pack, bpm: s.bpm, key: s.key, kind: s.kind, instrument: s.instrument, genre: s.genre, seconds: Math.round(s.duration * 10) / 10 };
}

function keepSounds(store: Store, samples: Sample[]) {
  for (const s of samples) store.sounds.set(`sound:${s.id}`, s);
  return samples.map((s) => `sound:${s.id}`);
}

function searchFilters(args: Record<string, unknown>): ChatFilters {
  const list = (v: unknown) => (Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : []);
  return {
    kind: str(args.kind) || null,
    genres: list(args.genres),
    types: list(args.types),
    instruments: list(args.instruments),
    bpmMin: num(args.bpmMin) ?? null,
    bpmMax: num(args.bpmMax) ?? null,
    key: str(args.key) || null,
    text: str(args.text),
  };
}

async function searchSounds(args: Record<string, unknown>, env: SkillEnv): Promise<SkillResult> {
  const found = await runSearch(str(args.title), searchFilters(args), env.hideDemo);
  const ref = `search:${env.store.items.size + 1}`;
  env.store.items.set(ref, found);
  const refs = keepSounds(env.store, found.samples);
  return { ok: true, refs: [ref, ...refs], data: { ref, title: found.title, total: found.total, widened: found.wider, sounds: found.samples.map(soundFact) } };
}

const PER_SLOT = 4;
async function buildKit(args: Record<string, unknown>, env: SkillEnv): Promise<SkillResult> {
  const parsed = str(args.key) ? parseMusicKey(str(args.key)) : null;
  const bpm = num(args.bpm);
  const brief = {
    genre: str(args.genre) || undefined,
    bpm: bpm ? Math.round(bpm) : undefined,
    keyRoot: parsed ? keyLabel(parsed).split(" ")[0] : undefined,
    keyMode: parsed && (parsed.mode === "major" || parsed.mode === "minor") ? parsed.mode : undefined,
  };
  const slots = await Promise.all(
    SLOTS.map(async (slot) => {
      const tries = kitAttempts(slot, brief);
      for (const query of tries) {
        const r = await call<SearchResult>("library_search", { query: { text: "", offset: 0, limit: PER_SLOT, hideDemo: env.hideDemo, ...query } as Partial<Query> }).catch(() => null);
        if (r?.samples.length) return { slot, samples: r.samples, exact: query === tries[0] };
      }
      return { slot, samples: [] as Sample[], exact: false };
    }),
  );
  const ref = `kit:${env.store.items.size + 1}`;
  env.store.items.set(ref, { brief, slots });
  const refs = slots.flatMap((s) => keepSounds(env.store, s.samples));
  return {
    ok: true,
    refs: [ref, ...refs],
    data: { ref, brief, slots: slots.map((s) => ({ part: s.slot.label, matchesEverything: s.exact, sounds: s.samples.map(soundFact) })) },
  };
}

async function similarSounds(args: Record<string, unknown>, env: SkillEnv): Promise<SkillResult> {
  const target = env.store.sounds.get(str(args.sound));
  if (!target) return fail("That sound is not in this conversation");
  if (target.source !== "cloud") return fail("Similar sounds work for sounds in the cloud catalogue, not your own files");
  const params = new URLSearchParams({ limit: "8" });
  if (args.compatibleKey === true) params.set("compatibleKey", "true");
  if (args.sameTempo === true) params.set("bpmTolerance", "3");
  const reply = await remote<{ status: string; results: { id: string; match: number }[] }>("GET", `/v1/sounds/${encodeURIComponent(target.id)}/similar?${params}`);
  if (reply.status !== "ready") return { ok: true, data: { pending: true, note: "This sound is still being analysed" } };
  const samples = await call<Sample[]>("samples_by_ids", { ids: reply.results.map((r) => r.id) });
  const match = new Map(reply.results.map((r) => [r.id, r.match]));
  const ref = `similar:${env.store.items.size + 1}`;
  // Shaped like a search, so the card lists the sounds the same way.
  const found: Found = { title: target.name, filters: { kind: null, genres: [], types: [], instruments: [], bpmMin: null, bpmMax: null, key: null, text: "" }, wider: false, samples, total: samples.length };
  env.store.items.set(ref, found);
  const refs = keepSounds(env.store, samples);
  return { ok: true, refs: [ref, ...refs], data: { ref, of: soundFact(target), basis: "sound fingerprint, medium accuracy", sounds: samples.map((s) => ({ ...soundFact(s), matchPercent: match.get(s.id) })) } };
}

function keep(env: SkillEnv, ref: string, value: unknown) {
  env.store.items.set(ref, value);
  return ref;
}

async function songSkill(name: string, args: Record<string, unknown>, env: SkillEnv): Promise<SkillResult> {
  if (name === "find_song") {
    const reply = await call<{ songs: Record<string, unknown>[] }>("music_find_song", { query: str(args.query) });
    for (const s of reply.songs) keep(env, String(s.ref), s);
    const ref = keep(env, `songs:${env.store.items.size + 1}`, reply.songs);
    return { ok: true, refs: [ref, ...reply.songs.map((s) => String(s.ref))], data: { ref, source: "Deezer", songs: reply.songs } };
  }
  if (name === "charts") {
    const reply = await call<{ songs: Record<string, unknown>[] }>("music_charts");
    for (const s of reply.songs) keep(env, String(s.ref), s);
    const ref = keep(env, `songs:${env.store.items.size + 1}`, reply.songs);
    return { ok: true, refs: [ref, ...reply.songs.map((s) => String(s.ref))], data: { ref, source: "Deezer chart", songs: reply.songs } };
  }
  if (name === "artist_info") {
    const a = await call<Record<string, unknown>>("music_artist", { query: str(args.query) });
    if (a.missing) return { ok: true, data: { found: false } };
    keep(env, String(a.ref), a);
    const top = (a.top as Record<string, unknown>[]) ?? [];
    for (const s of top) keep(env, String(s.ref), s);
    return { ok: true, refs: [String(a.ref), ...top.map((s) => String(s.ref))], data: { source: "Deezer", artist: a } };
  }
  if (name === "similar_artists") {
    const reply = await call<{ artists: Record<string, unknown>[] }>("music_similar_artists", { artistRef: str(args.artist) });
    for (const a of reply.artists) keep(env, String(a.ref), a);
    const ref = keep(env, `artists:${env.store.items.size + 1}`, reply.artists);
    return { ok: true, refs: [ref, ...reply.artists.map((a) => String(a.ref))], data: { ref, source: "Deezer", artists: reply.artists } };
  }
  const song = str(args.song);
  if (!env.store.items.has(song)) return fail("That song is not in this conversation");
  if (name === "song_details") {
    const s = await call<Record<string, unknown>>("music_song", { song });
    if (s.missing) return { ok: true, data: { found: false } };
    keep(env, song, { ...(env.store.items.get(song) as object), ...s });
    return { ok: true, refs: [song], data: { source: "Deezer", song: s, bpmNote: s.bpm ? undefined : "Deezer has no BPM for this song: use analyze_song" } };
  }
  // analyze_song
  const a = await call<{ bpm: number | null; key: string | null; seconds: number }>("music_analyze_preview", { song });
  const parsed = a.key ? parseMusicKey(a.key) : null;
  const facts = { ...a, camelot: parsed && camelot(parsed) ? camelotLabel(camelot(parsed)!) : null, source: "measured from Deezer's 30-second preview on this computer" };
  const ref = keep(env, `analysis:${env.store.items.size + 1}`, { song, ...facts });
  return { ok: true, refs: [ref, song], data: { ref, ...facts } };
}

async function analyzeFile(args: Record<string, unknown>, env: SkillEnv): Promise<SkillResult> {
  const path = env.files.get(str(args.file));
  if (!path) return fail("Drop the file on the assistant first");
  const a = await call<Record<string, unknown>>("music_analyze_file", { path }).catch((e) => {
    // Where the file is and what it is called stay on this computer.
    throw new Error(errorMessage(e).split(path).join("the file"));
  });
  const parsed = typeof a.key === "string" ? parseMusicKey(a.key) : null;
  const facts = { ...a, camelot: parsed && camelot(parsed) ? camelotLabel(camelot(parsed)!) : null, source: "measured from your file on this computer" };
  const ref = keep(env, `analysis:${env.store.items.size + 1}`, { file: str(args.file), ...facts });
  return { ok: true, refs: [ref, str(args.file)], data: { ref, ...facts } };
}

function keyInfo(args: Record<string, unknown>, env: SkillEnv): SkillResult {
  const key = parseMusicKey(str(args.key));
  if (!key) return fail(`"${str(args.key)}" is not a key`);
  const c = camelot(key);
  const data = {
    key: keyLabel(key),
    scale: scaleNotes(key),
    chords: diatonicChords(key).map((d) => `${d.degree} ${d.name}`),
    sevenths: diatonicChords(key, true).map((d) => `${d.degree} ${d.name}`),
    relative: relativeKey(key) ? keyLabel(relativeKey(key)!) : null,
    parallel: parallelKey(key) ? keyLabel(parallelKey(key)!) : null,
    camelot: c ? camelotLabel(c) : null,
    mixesWith: compatibleKeys(key).map((n) => ({ key: keyLabel(n.key), camelot: n.code, move: n.move })),
    source: "computed",
  };
  const ref = keep(env, `key:${env.store.items.size + 1}`, { ...data, tonic: key.tonic, mode: key.mode });
  return { ok: true, refs: [ref], data: { ref, ...data } };
}

function chordInfo(args: Record<string, unknown>, env: SkillEnv): SkillResult {
  const facts = chordFacts(str(args.chord));
  if (!facts) return fail(`"${str(args.chord)}" is not a chord symbol the app knows`);
  const ref = keep(env, `chord:${env.store.items.size + 1}`, facts);
  return { ok: true, refs: [ref], data: { ref, ...facts, source: "computed" } };
}

function tempoMath(args: Record<string, unknown>, env: SkillEnv): SkillResult {
  const bpm = num(args.bpm) ?? env.project?.bpm ?? undefined;
  if (!validBpm(bpm)) return fail("Give a tempo between 20 and 400 BPM");
  const to = num(args.toBpm);
  const data = { ...tempoFacts(bpm), delays: delayTable(bpm), stretch: validBpm(to) ? stretch(bpm, to) : null, source: "computed" };
  const ref = keep(env, `tempo:${env.store.items.size + 1}`, data);
  return { ok: true, refs: [ref], data: { ref, ...data } };
}

function transpose(args: Record<string, unknown>, env: SkillEnv): SkillResult {
  const chords = Array.isArray(args.chords) ? args.chords.filter((c): c is string => typeof c === "string") : [];
  const from = parseMusicKey(str(args.fromKey));
  const to = parseMusicKey(str(args.toKey));
  const steps = num(args.semitones) ?? (from && to ? semitonesBetween(from, to) : undefined);
  if (steps === undefined) return fail("Say how many semitones, or the key to move from and to");
  const flats = to ? keyLabel(to).includes("b") : steps < 0;
  const moved = chords.map((c) => ({ from: c, to: transposeChord(c, steps, flats) }));
  if (moved.some((m) => !m.to)) return fail(`Not chord symbols: ${moved.filter((m) => !m.to).map((m) => m.from).join(", ")}`);
  const ref = keep(env, `chords:${env.store.items.size + 1}`, { kind: "transposed", chords: moved.map((m) => m.to), steps });
  return { ok: true, refs: [ref], data: { ref, semitones: steps, chords: moved, source: "computed" } };
}

function makeChords(args: Record<string, unknown>, env: SkillEnv): SkillResult {
  const key = parseMusicKey(str(args.key) || env.project?.key || "");
  if (!key) return fail("Say which key");
  const style = styleFor(str(args.style));
  const p: Progression = makeProgression(key, style, Math.trunc(num(args.variation) ?? 0), usable(env.project?.bpm) ? env.project!.bpm! : 120);
  const ref = keep(env, `chords:${env.store.items.size + 1}`, { kind: "progression", progression: p });
  return { ok: true, refs: [ref], data: { ref, key: p.key, style: p.style, bars: p.symbols, source: "the app's chord engine (the same as the Chords page)" } };
}

export interface WebPage {
  ref: string;
  title: string;
  url: string;
  snippet: string;
  published?: string;
  /** Read in full, not only found. */
  read?: boolean;
}
interface WebReply {
  query: string;
  queries?: string[];
  results: { title: string; url: string; snippet?: string; published?: string | null; text?: string | null }[];
  /** Written by the search engine's machine from the pages. */
  summary?: string | null;
  provider?: string;
}

/** Search the web through the server's 9router. The pages go into the store without their text: the model reads that once, and the history stays small. */
async function searchWeb(body: { query: string; more?: string[]; read?: number; fresh?: boolean }, env: SkillEnv) {
  const reply = await remote<WebReply>("POST", "/v1/ai/web/search", body);
  const n = env.store.items.size + 1;
  const pages = reply.results.map((r, i) => ({ ref: `page:${n}.${i + 1}`, title: r.title, url: r.url, snippet: r.snippet ?? "", published: r.published ?? undefined, text: r.text || undefined }));
  for (const { text, ...page } of pages) keep(env, page.ref, { ...page, read: !!text } satisfies WebPage);
  return { n, reply, pages };
}

/** The web as sources with their links, never the model's memory. */
async function webSearch(args: Record<string, unknown>, env: SkillEnv): Promise<SkillResult> {
  const more = Array.isArray(args.more) ? args.more.filter((q): q is string => typeof q === "string" && q.length > 1).slice(0, 3) : [];
  const { n, reply, pages } = await searchWeb({ query: str(args.query), more, read: Math.round(Math.min(3, Math.max(0, num(args.read) ?? 2))), fresh: args.fresh === true }, env);
  const queries = reply.queries?.length ? reply.queries : [reply.query];
  const ref = keep(env, `web:${n}`, { queries, pages: pages.map((p) => p.ref) });
  if (!pages.length) return { ok: true, refs: [ref], data: { ref, queries, found: 0, note: "The web search found nothing" } };
  return { ok: true, refs: [ref, ...pages.map((p) => p.ref)], data: { ref, queries, by: reply.provider, summary: reply.summary || undefined, summaryNote: reply.summary ? "written by a machine from the pages; check it against them" : undefined, pages } };
}

/** One page a search returned, read in full so a fact can be checked. */
async function readPage(args: Record<string, unknown>, env: SkillEnv): Promise<SkillResult> {
  const page = env.store.items.get(str(args.page)) as WebPage | undefined;
  if (!page?.url) return fail("That page is not in this conversation");
  const reply = await remote<{ title: string; text: string }>("POST", "/v1/ai/web/read", { url: page.url });
  const title = reply.title || page.title;
  keep(env, page.ref, { ...page, title, read: true });
  return { ok: true, refs: [page.ref], data: { ref: page.ref, url: page.url, title, text: reply.text } };
}

/** What `song_key` found, as its card draws it. */
export interface SongKeyItem {
  song: { ref: string; title: string; artist: string; cover?: string; preview?: string };
  key: KeyVerdict | null;
  bpm: BpmVerdict | null;
  measured: { key: string | null; second: string | null; confidence: number | null; bpm: number | null } | null;
  /** Why there is no measurement or no web in the comparison. */
  notes: string[];
  deezerBpm: number | null;
  sources: { ref: string; site: string; url: string; key: string | null; bpm: number | null }[];
}
const HOW_SURE: Record<Sure, string> = {
  high: "independent sources agree",
  medium: "one good source, or a majority that not everyone shares: say so",
  low: "not settled: say it is uncertain and what each side says",
};

/**
 * A song's key and tempo from witnesses that do not know each other: this
 * computer's measurement of the preview, Deezer, and several web pages.
 */
async function songKey(args: Record<string, unknown>, env: SkillEnv): Promise<SkillResult> {
  const id = str(args.song);
  const known = env.store.items.get(id) as Record<string, unknown> | undefined;
  if (!known) return fail("That song is not in this conversation");
  const notes: string[] = [];
  const note = (what: string) => (e: unknown) => {
    notes.push(`${what}: ${errorMessage(e)}`);
    return null;
  };
  const [title, artist] = [str(known.title), str(known.artist)];
  const thai = /[\u0e00-\u0e7f]/.test(title + artist);
  const [details, heard, web] = await Promise.all([
    call<Record<string, unknown>>("music_song", { song: id }).catch(note("Deezer")),
    call<{ bpm: number | null; key: string | null; keySecond?: string | null; keyConfidence?: number | null }>("music_analyze_preview", { song: id }).catch(note("the preview could not be measured")),
    env.web
      ? searchWeb({ query: `${title} ${artist} key bpm`, more: [`${title} ${artist} camelot key tempo`, thai ? `คอร์ดเพลง ${title} ${artist} คีย์` : `${title} ${artist} sheet music original key`], read: 3 }, env).catch(note("the web search failed"))
      : null,
  ]);
  if (!env.web) notes.push("web search is off, so only the measurement and Deezer were compared");
  const song = { ...known, ...(details && !details.missing ? details : {}) };
  keep(env, id, song);
  const claims = (web?.pages ?? []).flatMap((page) => readClaim(page, title, artist) ?? []);
  const deezerBpm = num(details?.bpm) ?? null;
  const measured = heard && (heard.key || heard.bpm) ? { key: heard.key, second: heard.keySecond ?? null, confidence: heard.keyConfidence ?? null, bpm: heard.bpm } : null;
  if (heard && !measured) notes.push("the preview gave no clear key or tempo");
  const key = weighKey(claims, heard);
  const bpm = weighBpm(claims, heard, deezerBpm);
  const url = new Map((web?.pages ?? []).map((p) => [p.ref, p.url]));
  const sources = claims.map((c) => ({ ref: c.ref, site: c.site, url: url.get(c.ref) ?? "", key: c.key ? keyLabel(c.key) : null, bpm: c.bpm }));
  const item: SongKeyItem = { song: { ref: id, title, artist, cover: str(song.cover) || undefined, preview: str(song.preview) || undefined }, key, bpm, measured, notes, deezerBpm, sources };
  const ref = keep(env, `songkey:${env.store.items.size + 1}`, item);
  return {
    ok: true,
    refs: [ref, id, ...sources.map((s) => s.ref)],
    data: {
      ref,
      song: { ref: id, title, artist },
      key: key ? { ...key, howSure: HOW_SURE[key.sure] } : "no source states a key",
      bpm: bpm ? { ...bpm, howSure: HOW_SURE[bpm.sure] } : "no source states a tempo",
      measuredHere: measured,
      deezerBpm,
      sources,
      notes: notes.length ? notes : undefined,
      meaning: "by = who says it; others = who says otherwise; alsoCounted = the same beat counted at half or double speed; measured = this computer's analysis of the 30-second preview",
    },
  };
}

function noteInfo(args: Record<string, unknown>, env: SkillEnv): SkillResult {
  const hz = num(args.hz);
  const info = str(args.note) ? noteByName(str(args.note)) : hz !== undefined ? noteByHz(hz) : null;
  if (!info) return fail("Give a note such as A4 or C#2, or a frequency from 8 to 20000 Hz");
  const ref = keep(env, `note:${env.store.items.size + 1}`, info);
  return { ok: true, refs: [ref], data: { ref, ...info, tuning: "A4 = 440 Hz", source: "computed" } };
}

/** What a `calc:` card shows: the sum, and its result. */
export interface CalcItem {
  asked: string;
  result: string;
}
function calculate(args: Record<string, unknown>, env: SkillEnv): SkillResult {
  const expression = str(args.expression);
  const value = evaluate(expression);
  const item: CalcItem = { asked: expression, result: formatNumber(value) };
  const ref = keep(env, `calc:${env.store.items.size + 1}`, item);
  return { ok: true, refs: [ref], data: { ref, expression, value, shown: item.result, source: "computed" } };
}

function convert(args: Record<string, unknown>, env: SkillEnv): SkillResult {
  const [value, from, to] = [num(args.value) ?? NaN, str(args.from), str(args.to)];
  const result = convertUnits(value, from, to);
  if (result === null) return fail(`The app cannot convert ${from} to ${to}`);
  const item: CalcItem = { asked: `${formatNumber(value)} ${from}`, result: `${formatNumber(Number(result.toPrecision(7)))} ${to}` };
  const ref = keep(env, `calc:${env.store.items.size + 1}`, item);
  return { ok: true, refs: [ref], data: { ref, value, from, result, to, source: "computed" } };
}

function appHelp(args: Record<string, unknown>, env: SkillEnv): SkillResult {
  const topic = guideTopic(str(args.topic));
  if (!topic) return { ok: true, data: { covered: false, topics: GUIDE_IDS } };
  const lang = currentLanguage() === "th" ? "th" : "en";
  const ref = keep(env, `help:${topic.id}`, topic);
  return { ok: true, refs: [ref], data: { ref, title: topic.title[lang], steps: topic.steps[lang], page: topic.page ?? null, source: "the app's guide" } };
}

function projectNow(env: SkillEnv): SkillResult {
  const p = env.project;
  if (!p || !usable(p.bpm)) return { ok: true, data: { open: false, note: "No project tempo: FL Studio is closed or has not answered" } };
  const ref = keep(env, `project:${env.store.items.size + 1}`, p);
  return { ok: true, refs: [ref], data: { ref, name: p.name || "(not saved yet)", bpm: p.bpm, tempo: tempoLabel(p.bpm), key: p.key, source: "FL Studio, live" } };
}

/** The first sound a result holds: the one to play when a whole list is asked for. */
function firstSound(item: unknown): Sample | undefined {
  const found = item as { samples?: Sample[]; slots?: { samples: Sample[] }[] } | undefined;
  return found?.samples?.[0] ?? found?.slots?.find((s) => s.samples.length)?.samples[0];
}

/** The skills that show something: they act in the app at once and change no data. */
async function show(name: string, args: Record<string, unknown>, env: SkillEnv): Promise<SkillResult> {
  if (name === "open_page") {
    env.show.page(str(args.page) as Page);
    return { ok: true, data: { opened: args.page } };
  }
  const ref = str(name === "play" ? args.item : args.search);
  const item = env.store.items.get(ref);
  if (name === "show_in_library") {
    if (!(item as Found | undefined)?.filters) return fail("That search is not in this conversation");
    env.show.library(item as Found);
    return { ok: true, data: { shownInLibrary: (item as Found).title } };
  }
  if (ref.startsWith("song:") && item) {
    await playSong(ref);
    return { ok: true, data: { playing: (item as { title?: string }).title, part: "the 30-second preview" } };
  }
  const sound = env.store.sounds.get(ref) ?? firstSound(item);
  if (!sound) return fail("There is no such sound in this conversation");
  env.show.play(sound);
  return { ok: true, data: { playing: soundFact(sound).name } };
}

/** Run one skill the server passed on. Actions that need a confirmation are not run here. */
export async function runSkill(c: SkillCall, env: SkillEnv): Promise<SkillResult> {
  try {
    switch (c.name) {
      case "search_sounds": return await searchSounds(c.args, env);
      case "project_now": return projectNow(env);
      case "build_kit": return await buildKit(c.args, env);
      case "similar_sounds": return await similarSounds(c.args, env);
      case "find_song": case "charts": case "artist_info": case "similar_artists": case "song_details": case "analyze_song":
        return await songSkill(c.name, c.args, env);
      case "analyze_file": return await analyzeFile(c.args, env);
      case "key_info": return keyInfo(c.args, env);
      case "chord_info": return chordInfo(c.args, env);
      case "tempo_math": return tempoMath(c.args, env);
      case "transpose": return transpose(c.args, env);
      case "make_chords": return makeChords(c.args, env);
      case "song_key": return await songKey(c.args, env);
      case "note_info": return noteInfo(c.args, env);
      case "calculate": return calculate(c.args, env);
      case "convert_units": return convert(c.args, env);
      case "app_help": return appHelp(c.args, env);
      case "web_search": return await webSearch(c.args, env);
      case "read_page": return await readPage(c.args, env);
      case "play": case "open_page": case "show_in_library": return await show(c.name, c.args, env);
      // Waits for the user: the answer offers it as a button.
      default: return { ok: true, data: { done: false, note: `Not done. Offer ${c.name} as an action block; it runs when the user presses it` } };
    }
  } catch (e) {
    return fail(errorMessage(e));
  }
}

export type { Found };
