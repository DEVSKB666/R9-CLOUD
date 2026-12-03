/** Key detection. Port of tools/fl-chords/r9chords/key.py (same order of trust:
 *  the user's choice, FL's snap-to-scale, then the bass model learned from
 *  real songs). */
import { SCALES, mod } from "./theory";

const BASS_MAJOR = [0.2443, 0.0074, 0.0921, 0.0042, 0.0868, 0.1508, 0.0093, 0.2113, 0.0099, 0.1433, 0.0119, 0.0285];
const BASS_MINOR = [0.3046, 0.0064, 0.0223, 0.103, 0.0047, 0.1173, 0.0032, 0.1496, 0.1192, 0.0106, 0.1527, 0.0065];
const FIRST_MAJOR = [0.6996, 0.0049, 0.0077, 0.0049, 0.0207, 0.1265, 0.0049, 0.0439, 0.0049, 0.0723, 0.0049, 0.0049];
const FIRST_MINOR = [0.6595, 0.0049, 0.0049, 0.1185, 0.0049, 0.0334, 0.0049, 0.0334, 0.1064, 0.0049, 0.0182, 0.0061];
const PRIOR_MAJOR = 0.54;
const SHARPNESS = 30;
const MODE_ORDER = ["major", "minor", "dorian", "mixolydian", "phrygian", "harmonic minor", "lydian"];

export interface Key {
  tonic: number;
  mode: string;
  confident: boolean;
  source: "detected" | "fl" | "user";
}
const makeKey = (tonic: number, mode: string, confident = true, source: Key["source"] = "detected"): Key => ({
  tonic: mod(tonic, 12),
  mode,
  confident,
  source,
});

export interface NoteLike {
  pitch: number;
  onset: number;
  length: number;
}

export function bassHistogram(notes: NoteLike[], beatTicks: number, metric: (t: number) => number) {
  const hist = new Array(12).fill(0);
  for (const n of notes) hist[mod(n.pitch, 12)] += (n.length / beatTicks) * (0.5 + metric(n.onset));
  return hist;
}

const sum = (xs: number[]) => xs.reduce((a, b) => a + b, 0);

export function detect(notes: NoteLike[], beatTicks: number, metric: (t: number) => number): Key {
  const hist = bassHistogram(notes, beatTicks, metric);
  const total = sum(hist);
  if (!notes.length || total <= 0) return makeKey(0, "major", false);
  const share = hist.map((h) => h / total);
  const first = mod(notes[0].pitch, 12);
  const scores: [number, number, string][] = [];
  for (let tonic = 0; tonic < 12; tonic++) {
    for (const [mode, profile, start, prior] of [
      ["major", BASS_MAJOR, FIRST_MAJOR, PRIOR_MAJOR],
      ["minor", BASS_MINOR, FIRST_MINOR, 1 - PRIOR_MAJOR],
    ] as const) {
      let ll = 0;
      for (let pc = 0; pc < 12; pc++) ll += share[pc] * Math.log(profile[mod(pc - tonic, 12)]);
      ll = SHARPNESS * ll + Math.log(start[mod(first - tonic, 12)]) + Math.log(prior);
      scores.push([ll, tonic, mode]);
    }
  }
  let best = scores[0];
  for (const s of scores) if (s[0] > best[0]) best = s;
  const notesOf = (t: number, m: string) => (t + (m === "minor" ? 3 : 0)) % 12;
  let all = 0;
  let same = 0;
  for (const s of scores) {
    const w = Math.exp(s[0] - best[0]);
    all += w;
    if (notesOf(s[1], s[2]) === notesOf(best[1], best[2])) same += w;
  }
  return makeKey(best[1], best[2], same / all >= 0.9);
}

export function fromFlScale(root: number | null | undefined, helper: string | null | undefined): Key | null {
  if (root === null || root === undefined || !helper) return null;
  const parts = String(helper).replace(/ /g, "").split(",").filter((v) => v !== "");
  if (parts.some((v) => !/^-?\d+$/.test(v))) return null;
  const flags = parts.map(Number);
  if (flags.length !== 12) return null;
  const members = new Set(flags.flatMap((flag, pc) => (flag === 0 ? [pc] : [])));
  if (members.size === 0 || members.size === 12) return null;
  const r = mod(Math.trunc(root), 12);
  let best: [number, string] | null = null;
  for (const mode of MODE_ORDER) {
    const pcs = new Set(SCALES[mode].map((s) => mod(r + s, 12)));
    const same = pcs.size === members.size && [...members].every((m) => pcs.has(m));
    if (same) return makeKey(r, mode, true, "fl");
    if ([...members].every((m) => pcs.has(m))) {
      const fit = [...pcs].filter((p) => !members.has(p)).length;
      if (best === null || fit < best[0]) best = [fit, mode];
    }
  }
  if (best !== null) return makeKey(r, best[1], true, "fl");
  let closest = MODE_ORDER[0];
  let distance = Infinity;
  for (const mode of MODE_ORDER) {
    const pcs = new Set(SCALES[mode].map((s) => mod(r + s, 12)));
    const d = [...pcs].filter((p) => !members.has(p)).length + [...members].filter((m) => !pcs.has(m)).length;
    if (d < distance) {
      distance = d;
      closest = mode;
    }
  }
  return makeKey(r, closest, true, "fl");
}

export function resolve(
  notes: NoteLike[],
  beatTicks: number,
  metric: (t: number) => number,
  rootChoice: number | null = null,
  modeChoice: string | null = null,
  flRoot: number | null = null,
  flHelper: string | null = null,
): Key {
  if (rootChoice !== null && modeChoice !== null) return makeKey(rootChoice, modeChoice, true, "user");
  if (rootChoice === null && modeChoice === null) {
    const fl = fromFlScale(flRoot, flHelper);
    if (fl) return fl;
  }
  const detected = detect(notes, beatTicks, metric);
  const hist = bassHistogram(notes, beatTicks, metric);
  if (rootChoice !== null) {
    const weight = (m: string) => sum(SCALES[m].map((s) => hist[mod(rootChoice + s, 12)]));
    const mode = weight("minor") > weight("major") ? "minor" : "major";
    return makeKey(rootChoice, mode, true, "user");
  }
  if (modeChoice !== null) {
    let tonic = 0;
    let bestScore: [number, number] | null = null;
    for (let t = 0; t < 12; t++) {
      const score: [number, number] = [
        sum(SCALES[modeChoice].map((s) => hist[mod(t + s, 12)])) + 0.5 * hist[t],
        t === detected.tonic ? 1 : 0,
      ];
      if (bestScore === null || score[0] > bestScore[0] || (score[0] === bestScore[0] && score[1] > bestScore[1])) {
        bestScore = score;
        tonic = t;
      }
    }
    return makeKey(tonic, modeChoice, true, "user");
  }
  return detected;
}
