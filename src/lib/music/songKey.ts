/**
 * A song's key and tempo, weighed from several witnesses: what this computer
 * heard in the preview, what Deezer says, and what web pages say.
 *
 * Nothing here has a favourite. Every independent witness has a weight, and
 * the verdict says how sure it is and who says otherwise. Many "song key"
 * sites repeat the same automatic analysis, so together they count once;
 * sheet music, Hooktheory and Wikipedia are written by people and count double.
 */
import { camelot, camelotLabel, fromCamelot, keyLabel, notePc, parseMusicKey, type MusicKey } from "./theory";

export interface SongPage {
  ref: string;
  title: string;
  url: string;
  snippet?: string;
  text?: string;
}
export type SiteKind = "written" | "database" | "page";
export interface Claim {
  ref: string;
  site: string;
  kind: SiteKind;
  key: MusicKey | null;
  bpm: number | null;
}

/** Edited by people: sheet music, chord analysis, an encyclopedia. */
const WRITTEN = ["wikipedia.org", "musicnotes.com", "hooktheory.com", "sheetmusicplus.com", "sheetmusicdirect.com", "musescore.com", "virtualsheetmusic.com"];
/** Automatic analysis passed from site to site. */
const DATABASES = ["tunebat.com", "songbpm.com", "musicstax.com", "songdata.io", "getsongbpm.com", "getsongkey.com", "chosic.com", "notediscover.com", "spotify.com"];

// ---------------------------------------------------- is this page about it?

/** Words only: no case, accents or punctuation, one space between them. */
const plain = (text: string) => text.normalize("NFKD").replace(/[\u0300-\u036f]/g, "").toLowerCase().replace(/[^\p{L}\p{N}\p{M}]+/gu, " ").trim();

/** The title without "(feat. …)", "[Remastered]" or "- 2011 Remaster". */
export function coreTitle(title: string): string {
  const core = title
    .replace(/[([][^)\]]*[)\]]/g, " ")
    .replace(/\s+-\s+[^-]*(remaster|version|edit|mix|live|mono|stereo).*$/i, " ")
    .replace(/\s(feat|ft)\.?\s.*$/i, " ")
    .replace(/\s+/g, " ")
    .trim();
  return core || title.trim();
}
const mainArtist = (artist: string) => artist.split(/,|&|\sx\s|\sfeat\.?\s|\sft\.?\s/i)[0]!.trim() || artist;

const isThai = (text: string) => /[\u0e00-\u0e7f]/.test(text);
/** `part` as whole words of `text`; Thai has no spaces between words. */
const holds = (text: string, part: string) => !!part && (isThai(part) ? text.includes(part) : ` ${text} `.includes(` ${part} `));

/** Another recording has another key: "sped up", a cover, a live take. */
const OTHER_VERSION = /\b(remix|sped up|speed up|slowed|reverb|nightcore|live|acoustic|karaoke|instrumental|cover|8d)\b/;

export function siteOf(url: string): string {
  try {
    const parts = new URL(url).hostname.replace(/^www\./, "").split(".");
    const short = parts.length > 2 && /^(co|com|or|ac|go|gov|in|net|org|edu|mi)$/.test(parts[parts.length - 2]!) ? 3 : 2;
    return parts.slice(-short).join(".");
  } catch {
    return url;
  }
}

// ------------------------------------------------------- reading a statement

const NOTE = "[A-G](?:\\s?[♯#♭]|b(?![a-z])|[- ](?:sharp|flat)(?![a-z]))?";
const OR_NOTE = `(?:\\s*/\\s*${NOTE})?`;
const MODE = "[Mm]ajor|MAJOR|[Mm]inor|MINOR|[Mm]aj|[Mm]in|เมเจอร์|ไมเนอร์";
/** Ways to state a key. Each has the note in group 2 and the mode in group 3. */
const KEY_FORMS = [
  // "F minor", "C♯/D♭ Major", "E-flat major"
  new RegExp(`(^|[^A-Za-z])(${NOTE})${OR_NOTE}\\s*[-–:,]?\\s*(${MODE})(?![A-Za-z])`, "g"),
  // "with a C♯/D♭ key and a major mode"
  new RegExp(`(^|[^A-Za-z])(${NOTE})${OR_NOTE}\\s+key\\s+and\\s+an?\\s+(${MODE})\\s+mode`, "g"),
  // A table: "Key C♯/D♭ | Mode Major", "| Key | C♯/D♭ |" and the mode on its next row
  new RegExp(`([Kk]ey|KEY)[\\s|:,·*]{0,8}(${NOTE})${OR_NOTE}[\\s|,·*]{0,12}(?:[Mm]ode|MODE)[\\s|:*]{0,8}(${MODE})`, "g"),
  // "Key: Fm", "คีย์ Bbm"
  /([Kk]ey|KEY|คีย์|[Tt]onality)\s*(?:of|is|in|:|=|-|–|คือ|เพลง)?\s*([A-G][♯#♭b]?)(m)(?![A-Za-z])/g,
];
const CAMELOT = [/[Cc]amelot[^.\n]{0,40}?[^0-9A-Za-z](1[0-2]|[1-9])([AB])(?![0-9A-Za-z])/, /(?:^|[^0-9A-Za-z])(1[0-2]|[1-9])([AB])(?![0-9A-Za-z])[^.\n]{0,20}[Cc]amelot/];

function noteOf(raw: string): number | null {
  const mark = raw.slice(1);
  return notePc(raw[0]! + (/[♯#]|sharp/.test(mark) ? "#" : /[♭b]|flat/.test(mark) ? "b" : ""));
}

/** "A major hit" is no key: the word after it says what the "A" is. */
function isArticle(text: string, at: number, end: number, note: string): boolean {
  if (note !== "A") return false;
  const after = text.slice(end).match(/^\s+([a-z]{3,})/)?.[1];
  if (!after || /^(key|keys|scale|with|and|mode|tonality|but)$/.test(after)) return false;
  return !/(key|scale|คีย์)\s*(of|is|:)?\s*$/i.test(text.slice(0, at));
}

/** The first key a text states, or null. */
export function readKey(text: string): MusicKey | null {
  let best: { at: number; key: MusicKey } | null = null;
  for (const form of KEY_FORMS) {
    for (const m of text.matchAll(form)) {
      const at = m.index + m[1]!.length;
      if (best && at >= best.at) break;
      const tonic = noteOf(m[2]!);
      if (tonic === null || isArticle(text, at, m.index + m[0].length, m[2]!)) continue;
      const mode = m[3] === "m" || m[3] === "ไมเนอร์" || /^min/i.test(m[3]!) ? "minor" : "major";
      best = { at, key: { tonic, mode } };
      break;
    }
  }
  if (best) return best.key;
  for (const form of CAMELOT) {
    const m = text.match(form);
    if (m) return fromCamelot(Number(m[1]), m[2] as "A" | "B");
  }
  return null;
}

/** The first tempo a text states, 40-250 BPM, or null. */
export function readBpm(text: string): number | null {
  const forms = [/(\d{2,3}(?:\.\d{1,2})?)\s*(?:BPM|bpm|Bpm|beats per minute|บีพีเอ็ม)/g, /(?:BPM|bpm|Bpm|[Tt]empo|TEMPO)\s*(?:of|is|:|=|คือ)?\s*(?:about|around|~|≈|ประมาณ)?\s*(\d{2,3}(?:\.\d{1,2})?)(?![\d:%])/g];
  let best: { at: number; bpm: number } | null = null;
  for (const form of forms)
    for (const m of text.matchAll(form)) {
      const bpm = Number(m[1]);
      if (bpm < 40 || bpm > 250) continue;
      if (!best || m.index < best.at) best = { at: m.index, bpm };
      break;
    }
  return best?.bpm ?? null;
}

/** What one page says about the song; null when it is about something else or says nothing. */
export function readClaim(page: SongPage, title: string, artist: string): Claim | null {
  const core = coreTitle(title);
  const name = plain(core);
  const heading = plain(page.title);
  const body = page.text ?? "";
  const all = plain([page.title, page.snippet ?? "", page.url, body].join(" "));
  if (!holds(all, name) || !holds(all, plain(mainArtist(artist)))) return null;
  const version = heading.match(OTHER_VERSION)?.[0];
  if (version && !holds(plain(title), version)) return null;
  // A page about the song states its key first; in a list only the rest of the title's own line is about it.
  const about = holds(heading, name);
  const parts = [page.title, page.snippet ?? "", body].map((text) => {
    if (about) return text;
    const at = text.toLowerCase().indexOf(core.toLowerCase());
    return at < 0 ? "" : text.slice(at, at + 200).split("\n")[0]!;
  });
  const first = <T>(read: (text: string) => T | null) => parts.reduce<T | null>((found, text) => found ?? (text ? read(text) : null), null);
  const key = first(readKey);
  const bpm = first(readBpm);
  if (!key && bpm === null) return null;
  const site = siteOf(page.url);
  return { ref: page.ref, site, kind: WRITTEN.includes(site) ? "written" : DATABASES.includes(site) ? "database" : "page", key, bpm };
}

// --------------------------------------------------------------- the verdict

export type Sure = "high" | "medium" | "low";
export interface Heard {
  key: string | null;
  /** 0-1: how much of the preview agrees on the key. */
  keyConfidence?: number | null;
  bpm: number | null;
}
/** The name of this computer's own measurement among the witnesses. */
export const MEASURED = "measured";

interface Voice<T> {
  by: string[];
  weight: number;
  value: T;
}
interface Side<T> {
  value: T;
  by: string[];
  weight: number;
  voices: number;
}

/** One voice per written page or site, and one for all databases together. */
function voicesOf<T>(claims: Claim[], read: (c: Claim) => T | null, same: (a: T, b: T) => boolean): { voices: Voice<T>[]; outvoted: Voice<T>[] } {
  const seen = new Set<string>();
  const said = claims.flatMap((c) => {
    const value = read(c);
    if (value === null || seen.has(c.site)) return [];
    seen.add(c.site);
    return [{ site: c.site, kind: c.kind, value }];
  });
  const alone = (kind: SiteKind, weight: number) => said.filter((s) => s.kind === kind).map((s) => ({ by: [s.site], weight, value: s.value }));
  const groups: Voice<T>[] = [];
  for (const s of said.filter((x) => x.kind === "database")) {
    const group = groups.find((g) => same(g.value, s.value));
    if (group) group.by.push(s.site);
    else groups.push({ by: [s.site], weight: 1, value: s.value });
  }
  groups.sort((a, b) => b.by.length - a.by.length);
  return { voices: [...alone("written", 2), ...alone("page", 1), ...groups.slice(0, 1)], outvoted: groups.slice(1) };
}

function sides<T>(voices: Voice<T>[], same: (a: T, b: T) => boolean): Side<T>[] {
  const out: Side<T>[] = [];
  for (const v of voices) {
    const side = out.find((s) => same(s.value, v.value));
    if (side) {
      side.by.push(...v.by);
      side.weight += v.weight;
      side.voices += 1;
    } else out.push({ value: v.value, by: [...v.by], weight: v.weight, voices: 1 });
  }
  return out.sort((a, b) => b.weight - a.weight);
}

/** Sure needs two witnesses that do not know each other, and hardly anyone against. */
function sureOf(top: Side<unknown>, against: number): Sure {
  if (top.voices >= 2 && top.weight >= against * 3) return "high";
  if ((top.voices >= 2 && top.weight > against) || (top.weight >= 2 && against === 0)) return "medium";
  return "low";
}

export interface KeyVerdict {
  key: string;
  camelot: string | null;
  sure: Sure;
  by: string[];
  others: { key: string; camelot: string | null; by: string[] }[];
}
const label = (key: MusicKey) => ({ key: keyLabel(key), camelot: camelot(key) ? camelotLabel(camelot(key)!) : null });

export function weighKey(claims: Claim[], heard: Heard | null): KeyVerdict | null {
  const same = (a: MusicKey, b: MusicKey) => a.tonic === b.tonic && a.mode === b.mode;
  const { voices, outvoted } = voicesOf(claims, (c) => c.key, same);
  const measured = heard?.key ? parseMusicKey(heard.key) : null;
  if (measured) voices.push({ by: [MEASURED], weight: (heard!.keyConfidence ?? 1) >= 0.5 ? 1 : 0.5, value: measured });
  const [top, ...rest] = sides(voices, same);
  if (!top) return null;
  const others = [...rest, ...outvoted.filter((o) => !same(o.value, top.value))];
  return { ...label(top.value), sure: sureOf(top, rest[0]?.weight ?? 0), by: top.by, others: others.map((o) => ({ ...label(o.value), by: o.by })) };
}

export interface BpmVerdict {
  bpm: number;
  sure: Sure;
  by: string[];
  /** The same beat counted at half or double speed, when somebody counts it so. */
  alsoCounted: number | null;
  others: { bpm: number; by: string[] }[];
}

export function weighBpm(claims: Claim[], heard: Heard | null, deezer: number | null): BpmVerdict | null {
  const same = (a: number, b: number) => Math.abs(a - b) <= Math.max(1, a * 0.01);
  const beat = (a: number, b: number) => same(a, b) || same(a, b * 2) || same(a * 2, b);
  const { voices, outvoted } = voicesOf(claims, (c) => c.bpm, same);
  if (deezer) voices.push({ by: ["deezer.com"], weight: 1, value: deezer });
  if (heard?.bpm) voices.push({ by: [MEASURED], weight: 1, value: heard.bpm });
  const [top, ...rest] = sides(voices, beat);
  if (!top) return null;
  // Within one beat, the way most count it; the other way is worth a mention.
  const [main, other] = sides(voices.filter((v) => beat(top.value, v.value)), same);
  const sure = sureOf(top, rest[0]?.weight ?? 0);
  const round = (n: number) => Math.round(n * 10) / 10;
  return {
    bpm: round(main!.value),
    sure: sure === "high" && other && other.weight >= main!.weight ? "medium" : sure,
    by: main!.by,
    alsoCounted: other ? round(other.value) : null,
    others: [...rest, ...outvoted.filter((o) => !beat(o.value, top.value))].map((o) => ({ bpm: round(o.value), by: o.by })),
  };
}
