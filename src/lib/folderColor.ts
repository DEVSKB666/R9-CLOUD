// A stable accent colour for a sample pack sub-folder, so folders read apart at
// a glance. Folder names are free strings with no colour metadata, so we infer:
// first by the kind of sound the name suggests (drums, bass, vocals…), then, for
// anything unrecognised, a deterministic hash so the same name always gets the
// same colour. Colours are mid-saturation and read on both the dark and light
// surfaces; they sit on small dots and left bars, never as text, so they stay
// secondary to the page's amber signal accent.

/** Shared palette — each hue is legible on `--ink` (dark) and the light surface. */
const PALETTE = {
  coral: "#ff6b5e",
  orange: "#fb923c",
  amber: "#fbbf24",
  green: "#4ade80",
  teal: "#34d399",
  cyan: "#22d3ee",
  blue: "#60a5fa",
  violet: "#a78bfa",
  purple: "#c084fc",
  pink: "#f472b6",
} as const;

type Hue = keyof typeof PALETTE;

// Keyword → hue. First group whose keyword appears in the folder name wins, so
// order from most specific to most general.
const RULES: [Hue, string[]][] = [
  ["coral", ["kick", "snare", "clap", "hat", "hihat", "perc", "tom", "rim", "cymbal", "drum", "break", "fill"]],
  ["violet", ["808", "sub", "reese", "bass"]],
  ["pink", ["piano", "rhodes", "organ", "keys", "key"]],
  ["amber", ["synth", "lead", "pad", "pluck", "arp", "chord", "stab", "melody", "melodic"]],
  ["teal", ["vocal", "vox", "acap", "adlib", "phrase", "voice"]],
  ["cyan", ["fx", "riser", "sweep", "impact", "noise", "foley", "texture", "atmos", "ambient", "drone"]],
  ["orange", ["guitar", "string", "brass", "horn", "flute", "sax", "live"]],
  ["green", ["loop"]],
  ["blue", ["one-shot", "oneshot", "one shot", "shot", "hit", "single"]],
];

const FALLBACK: Hue[] = ["coral", "orange", "amber", "green", "teal", "cyan", "blue", "violet", "purple", "pink"];

/** Small, stable string hash (FNV-1a style) for the fallback colour. */
function hash(text: string): number {
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) {
    h ^= text.charCodeAt(i);
    h = Math.imul(h, 0x01000193);
  }
  return h >>> 0;
}

/** The accent colour for a folder name. Deterministic for a given name. */
export function folderColor(name: string): string {
  const lower = name.toLowerCase();
  for (const [hue, keywords] of RULES) {
    if (keywords.some((word) => lower.includes(word))) return PALETTE[hue];
  }
  return PALETTE[FALLBACK[hash(lower) % FALLBACK.length]];
}
