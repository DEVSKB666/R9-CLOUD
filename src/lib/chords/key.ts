/** Key detection. Port of tools/fl-chords/r9chords/key.py (same order of trust:
 *  the user's choice, FL's snap-to-scale, then Krumhansl-Kessler over the bass). */
import { SCALES, mod } from "./theory";

const KK_MAJOR = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
const KK_MINOR = [6.33, 2.68, 3.52, 5.38, 2.6, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];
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

function pearson(xs: number[], ys: number[]) {
  const n = xs.length;
  let mx = 0;
  let my = 0;
  for (let i = 0; i < n; i++) mx += xs[i];
  for (let i = 0; i < n; i++) my += ys[i];
  mx /= n;
  my /= n;
  let sxy = 0;
  let sxx = 0;
  let syy = 0;
  for (let i = 0; i < n; i++) sxy += (xs[i] - mx) * (ys[i] - my);
  for (let i = 0; i < n; i++) sxx += (xs[i] - mx) ** 2;
  for (let i = 0; i < n; i++) syy += (ys[i] - my) ** 2;
  if (sxx <= 0 || syy <= 0) return 0;
  return sxy / (sxx * syy) ** 0.5;
}

export function bassHistogram(notes: NoteLike[], beatTicks: number, metric: (t: number) => number) {
  const hist = new Array(12).fill(0);
  for (const n of notes) hist[mod(n.pitch, 12)] += (n.length / beatTicks) * (0.5 + metric(n.onset));
  return hist;
}

const sum = (xs: number[]) => xs.reduce((a, b) => a + b, 0);

export function detect(notes: NoteLike[], beatTicks: number, metric: (t: number) => number): Key {
  const hist = bassHistogram(notes, beatTicks, metric);
  if (!notes.length || sum(hist) <= 0) return makeKey(0, "major", false);
  const first = mod(notes[0].pitch, 12);
  const last = mod(notes[notes.length - 1].pitch, 12);
  const scores: [number, number, string][] = [];
  for (let tonic = 0; tonic < 12; tonic++) {
    for (const [mode, profile] of [
      ["major", KK_MAJOR],
      ["minor", KK_MINOR],
    ] as const) {
      const rotated = Array.from({ length: 12 }, (_, pc) => profile[mod(pc - tonic, 12)]);
      let score = pearson(hist, rotated);
      if (first === tonic) score += 0.06;
      if (last === tonic) score += 0.06;
      scores.push([score, tonic, mode]);
    }
  }
  scores.sort((a, b) => (b[0] - a[0]) || (a[1] - b[1]) || (a[2] < b[2] ? -1 : a[2] > b[2] ? 1 : 0));
  const [best, second] = scores;
  const confident = best[0] >= 0.65 && best[0] - second[0] >= 0.08;
  if (confident) return makeKey(best[1], best[2], true);
  const close = scores.filter((s) => best[0] - s[0] <= 0.1);
  for (const [, tonic, mode] of close) if (tonic === first) return makeKey(tonic, mode, false);
  let pick = close[0];
  for (const s of close) {
    if (hist[s[1]] > hist[pick[1]] || (hist[s[1]] === hist[pick[1]] && s[0] > pick[0])) pick = s;
  }
  return makeKey(pick[1], pick[2], false);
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
