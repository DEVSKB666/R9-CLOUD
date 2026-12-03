/**
 * Style profiles. Port of tools/fl-chords/r9chords/styles.py.
 * `quality` is an ordered list (not an object): JavaScript would move numeric
 * keys such as "7" and "9" to the front and change the order the Python engine uses.
 */

export const STYLE_NAMES = [
  "Pop",
  "EDM / Future Bass",
  "Trap / Hip-hop",
  "R&B / Neo-Soul",
  "Lo-fi / Jazz",
  "House / Deep",
  "Basic",
] as const;
export type StyleName = (typeof STYLE_NAMES)[number];
export const DEFAULT_STYLE = 6;

export interface Style {
  quality: [string, number][];
  major: number[][];
  minor: number[][];
  retro: boolean;
  /** Only the scale's major and minor chords, always in key. */
  basic?: boolean;
  rhythm: string;
  voicing: string;
}

export const STYLES: Record<StyleName, Style> = {
  Pop: {
    quality: [["maj", 0.35], ["min", 0.35], ["sus2", 0.0], ["sus4", 0.0], ["add9", 0.1], ["dim", -0.1],
      ["7", 0.0], ["maj7", -0.15], ["m7", -0.15], ["m7b5", -0.3]],
    major: [[0, 7, 9, 5], [9, 5, 0, 7], [0, 9, 5, 7], [0, 5, 7, 5], [5, 7, 9, 0]],
    minor: [[0, 8, 3, 10], [0, 5, 8, 7], [0, 10, 8, 10], [0, 8, 10, 0]],
    retro: true, rhythm: "Sustain", voicing: "Close",
  },
  "EDM / Future Bass": {
    quality: [["maj", 0.2], ["min", 0.2], ["add9", 0.35], ["madd9", 0.25], ["sus2", 0.25], ["sus4", 0.1],
      ["maj7", 0.2], ["m7", 0.15], ["maj9", 0.1], ["m9", 0.05], ["7", -0.1], ["dim", -0.3], ["m7b5", -0.3]],
    major: [[9, 5, 0, 7], [5, 7, 4, 9], [0, 7, 9, 5], [5, 7, 9, 9], [0, 4, 5, 7]],
    minor: [[0, 8, 3, 10], [0, 8, 10, 3], [8, 10, 0, 0], [0, 5, 8, 10], [0, 3, 10, 8]],
    retro: true, rhythm: "Follow bass", voicing: "Wide",
  },
  "Trap / Hip-hop": {
    quality: [["min", 0.4], ["maj", 0.1], ["m7", 0.2], ["madd9", 0.15], ["dim", 0.05], ["sus2", 0.0],
      ["maj7", 0.0], ["7", -0.1], ["m7b5", -0.1]],
    major: [[9, 5, 0, 7], [0, 4, 5, 5]],
    minor: [[0, 8, 0, 8], [0, 5, 0, 5], [0, 1, 0, 1], [0, 10, 8, 7], [0, 8, 3, 10], [0, 3, 8, 7]],
    retro: true, rhythm: "Follow bass", voicing: "Close",
  },
  "R&B / Neo-Soul": {
    quality: [["maj7", 0.4], ["m7", 0.4], ["m9", 0.5], ["maj9", 0.5], ["9", 0.3], ["7", 0.2], ["m11", 0.35],
      ["7sus4", 0.2], ["6", 0.1], ["m6", 0.1], ["add9", 0.1], ["m7b5", 0.1], ["dim7", 0.0],
      ["maj", -0.4], ["min", -0.4]],
    major: [[2, 7, 0, 0], [5, 4, 9, 2], [9, 2, 7, 0], [0, 9, 2, 7], [5, 7, 4, 9]],
    minor: [[0, 5, 0, 5], [0, 5, 10, 3], [2, 7, 0, 0], [0, 8, 5, 7]],
    retro: false, rhythm: "Sustain", voicing: "Rootless",
  },
  "Lo-fi / Jazz": {
    quality: [["maj7", 0.5], ["m7", 0.4], ["m9", 0.5], ["maj9", 0.4], ["9", 0.25], ["7", 0.2], ["6", 0.2],
      ["m6", 0.1], ["m7b5", 0.15], ["dim7", 0.05], ["7sus4", 0.1], ["maj", -0.5], ["min", -0.5]],
    major: [[2, 7, 0, 0], [0, 9, 2, 7], [5, 5, 0, 0], [4, 9, 2, 7], [5, 10, 0, 0]],
    minor: [[2, 7, 0, 0], [0, 5, 10, 3], [8, 7, 0, 0], [0, 10, 8, 7]],
    retro: false, rhythm: "Sustain", voicing: "Drop-2",
  },
  "House / Deep": {
    quality: [["m7", 0.5], ["m9", 0.5], ["m11", 0.3], ["maj7", 0.3], ["maj9", 0.2], ["9", 0.1], ["min", 0.0],
      ["maj", 0.0], ["7", -0.1], ["add9", 0.1], ["sus2", 0.05]],
    major: [[9, 5, 0, 7], [2, 7, 0, 9], [0, 5, 0, 5]],
    minor: [[0, 5, 0, 5], [0, 10, 0, 10], [0, 7, 0, 7], [0, 8, 10, 0], [0, 3, 5, 10]],
    retro: true, rhythm: "Offbeat", voicing: "Close",
  },
  // Dance basics: plain major and minor chords of the song's scale only, so
  // nothing ever sounds off in any key (no dim, 7ths or borrowed chords).
  Basic: {
    quality: [["maj", 0.4], ["min", 0.37]],
    major: [[0, 7, 9, 5], [9, 5, 0, 7], [0, 5, 7, 5], [5, 7, 9, 9], [0, 9, 5, 7]],
    minor: [[0, 8, 3, 10], [0, 5, 8, 10], [0, 10, 8, 10], [0, 8, 10, 0], [0, 3, 10, 8]],
    retro: true, rhythm: "Sam Cha", voicing: "Close", basic: true,
  },
};

export function qualityBonus(style: Style, quality: string): number | undefined {
  const hit = style.quality.find(([q]) => q === quality);
  return hit ? hit[1] : undefined;
}

/** "from,to" offset pairs that appear in the style's loops. */
export function bigrams(style: Style, minor: boolean): Set<string> {
  const pairs = new Set<string>();
  for (const loop of minor ? style.minor : style.major) {
    for (let i = 0; i < loop.length; i++) {
      const a = loop[i];
      const b = loop[(i + 1) % loop.length];
      if (a !== b) pairs.add(`${a},${b}`);
    }
  }
  return pairs;
}
