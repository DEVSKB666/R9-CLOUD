/** Voicings and voice leading. Port of tools/fl-chords/r9chords/voicing.py. */
import type { Segment } from "./segment";
import { Chord, QUALITIES, compareTuples, mod } from "./theory";

export const VOICING_MODES = ["Close", "Open", "Drop-2", "Wide", "Rootless"] as const;
export type VoicingMode = (typeof VOICING_MODES)[number];
const KEEP_PER_CHORD = 16;
const DOUBLING_COST: Record<number, number> = { 0: 0.0, 7: 0.05, 3: 0.25, 4: 0.25 };

export type Shape = number[];

export function toneClasses(chord: Chord, voices: number, bassPc: number, rootless: boolean): number[] {
  const order = [...QUALITIES[chord.quality][2]];
  if (rootless && order.length > 3 && order.includes(0)) order.splice(order.indexOf(0), 1);
  const bassInterval = mod(bassPc - chord.root, 12);
  if (bassInterval !== 0 && order.includes(bassInterval) && order.length > 2) {
    order.splice(order.indexOf(bassInterval), 1);
    order.push(bassInterval);
  }
  return order.slice(0, voices).map((iv) => mod(chord.root + iv, 12));
}

/** itertools.combinations_with_replacement */
function combinationsWithReplacement<T>(items: T[], r: number): T[][] {
  const out: T[][] = [];
  const walk = (start: number, acc: T[]) => {
    if (acc.length === r) {
      out.push(acc);
      return;
    }
    for (let i = start; i < items.length; i++) walk(i, [...acc, items[i]]);
  };
  walk(0, []);
  return out;
}

function doublings(chord: Chord, tones: number[], voices: number): [number[], number][] {
  const missing = voices - tones.length;
  if (missing <= 0) return [[[], 0.0]];
  let present = [0, 7, 3, 4].map((iv) => mod(chord.root + iv, 12)).filter((pc) => tones.includes(pc));
  if (!present.length) present = [...tones];
  return combinationsWithReplacement(present, missing).map((combo) => {
    let cost = 0;
    for (const pc of combo) cost += DOUBLING_COST[mod(pc - chord.root, 12)] ?? 0.4;
    return [combo, cost];
  });
}

const shapeKey = (s: Shape) => s.join(",");

function withDoubles(notes: Shape, pcs: number[]): Shape[] {
  let shapes = new Map<string, Shape>([[shapeKey(notes), notes]]);
  for (const pc of pcs) {
    const grown = new Map<string, Shape>();
    for (const shape of shapes.values()) {
      for (const p of shape) {
        if (mod(p, 12) !== pc) continue;
        for (const q of [p + 12, p - 12]) {
          if (!shape.includes(q)) {
            const next = [...shape, q].sort((a, b) => a - b);
            grown.set(shapeKey(next), next);
          }
        }
      }
    }
    shapes = grown;
  }
  return [...shapes.values()];
}

function closeStacks(pcs: number[], low: number): Shape[] {
  const base = [...new Set(pcs)].sort((a, b) => a - b);
  const out: Shape[] = [];
  for (let r = 0; r < base.length; r++) {
    const seq = [...base.slice(r), ...base.slice(0, r)];
    for (const shift of [0, 12]) {
      const notes = [low + mod(seq[0] - low, 12) + shift];
      for (const pc of seq.slice(1)) notes.push(notes[notes.length - 1] + (mod(pc - notes[notes.length - 1], 12) || 12));
      out.push(notes);
    }
  }
  return out;
}

function shapes(close: Shape, mode: VoicingMode): Shape[] {
  const sortedCopy = (n: Shape) => [...n].sort((a, b) => a - b);
  if (mode === "Close" || mode === "Rootless") {
    const out = [close];
    if (mode === "Rootless" && close.length >= 4) {
      const notes = [...close];
      notes[notes.length - 2] -= 12;
      out.push(sortedCopy(notes));
    }
    return out;
  }
  if (mode === "Open") {
    const out: Shape[] = [];
    if (close.length >= 3) {
      const notes = [...close];
      notes[1] += 12;
      out.push(sortedCopy(notes));
    }
    out.push(close);
    return out;
  }
  if (mode === "Drop-2") {
    const notes = [...close];
    if (close.length >= 4) notes[notes.length - 2] -= 12;
    else if (close.length >= 3) notes[1] += 12;
    return [sortedCopy(notes)];
  }
  return [sortedCopy(close.map((p, i) => (i % 2 ? p + 12 : p))), close]; // Wide
}

function staticCost(notes: Shape, center: number): number {
  let total = 0;
  for (const n of notes) total += n;
  let cost = Math.abs(total / notes.length - center) * 0.08;
  for (let i = 0; i < notes.length; i++) {
    for (let j = i + 1; j < notes.length; j++) if (notes[j] - notes[i] === 13) cost += 0.6;
  }
  if (notes.length > 1 && notes[1] - notes[0] <= 2 && notes[0] < 60) cost += 0.4;
  return cost;
}

export function voicingOptions(chord: Chord, voices: number, mode: VoicingMode, bassPc: number, low: number, center: number): [Shape, number][] {
  const tones = toneClasses(chord, voices, bassPc, mode === "Rootless");
  const doubles = doublings(chord, tones, voices);
  const high = center + (mode === "Close" || mode === "Rootless" ? 12 : 19);
  const found = new Map<string, [Shape, number]>();
  const fallback = new Map<string, [Shape, number]>();
  for (const close of closeStacks(tones, low)) {
    for (const shape of shapes(close, mode)) {
      for (const [pcs, cost] of doubles) {
        for (const full of withDoubles(shape, pcs)) {
          if (full.length !== voices || new Set(full).size !== voices) continue;
          const total = staticCost(full, center) + cost;
          const k = shapeKey(full);
          if (full[0] < low || full[full.length - 1] > high) {
            const known = fallback.get(k);
            if (full[0] >= low && (!known || total < known[1])) fallback.set(k, [full, total + 1.0]);
            continue;
          }
          const known = found.get(k);
          if (!known || total < known[1]) found.set(k, [full, total]);
        }
      }
    }
  }
  const pool = found.size ? found : fallback;
  return [...pool.values()].sort((a, b) => compareTuples([a[1], ...a[0]], [b[1], ...b[0]])).slice(0, KEEP_PER_CHORD);
}

function movement(a: Shape, b: Shape) {
  let total = 0;
  if (a.length === b.length) {
    for (let i = 0; i < b.length; i++) total += Math.abs(a[i] - b[i]);
    return total / b.length;
  }
  for (const y of b) total += Math.min(...a.map((x) => Math.abs(x - y)));
  return total / b.length;
}

function topLine(a: Shape, b: Shape) {
  const d = Math.abs(a[a.length - 1] - b[b.length - 1]);
  if (d === 0) return 0.0;
  if (d <= 2) return -0.15;
  if (d <= 4) return 0.1;
  return 0.1 + 0.15 * (d - 4);
}

export function lead(chords: Chord[], segments: Segment[], voices = 4, mode: VoicingMode = "Close", center = 67): Shape[] {
  if (!chords.length) return [];
  const cache = new Map<string, [Shape, number][]>();
  const options = chords.map((chord, i) => {
    const seg = segments[i];
    const low = Math.trunc(Math.max(seg.maxPitch + 5, seg.anchorPitch + 12, center - 9));
    const key = `${chord.key}|${voices}|${mode}|${seg.anchor}|${low}|${center}`;
    if (!cache.has(key)) cache.set(key, voicingOptions(chord, voices, mode, seg.anchor, low, center));
    return cache.get(key)!;
  });
  let costs = options[0].map(([, cost]) => cost);
  const back: number[][] = [options[0].map(() => -1)];
  for (let t = 1; t < options.length; t++) {
    const prev = options[t - 1];
    const next: number[] = [];
    const pointers: number[] = [];
    for (const [shape, stat] of options[t]) {
      let best: number | null = null;
      let arg = 0;
      prev.forEach(([prevShape], i) => {
        const c = costs[i] + movement(prevShape, shape) + topLine(prevShape, shape);
        if (best === null || c < best) {
          best = c;
          arg = i;
        }
      });
      next.push((best as unknown as number) + stat);
      pointers.push(arg);
    }
    costs = next;
    back.push(pointers);
  }
  let j = 0;
  costs.forEach((c, i) => {
    if (c < costs[j]) j = i;
  });
  const result: Shape[] = [];
  for (let t = options.length - 1; t >= 0; t--) {
    result.push(options[t][j][0]);
    j = back[t][j];
  }
  return result.reverse();
}
