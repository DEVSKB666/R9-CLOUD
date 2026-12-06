/**
 * Sound types and genres understood in the search box. Mirrors the vocabulary in
 * `crates/library/src/sound_types.rs` (the classifier the filters count with).
 */
const TYPE_ALIASES: Record<string, string[]> = {
  kick: ["kick", "kicks", "kck", "bass drum", "bass drums"],
  snare: ["snare", "snares"],
  clap: ["clap", "claps"],
  "hi-hat": ["hat", "hats", "hihat", "hihats", "hi-hat", "hi-hats", "hi hat", "hi hats", "open hat", "closed hat"],
  cymbal: ["cymbal", "cymbals", "crash", "ride"],
  tom: ["tom", "toms"],
  rim: ["rim", "rimshot", "rimshots"],
  fill: ["fill", "fills"],
  "top loop": ["top loop", "top loops", "tops"],
  break: ["break", "breaks", "breakbeat"],
  shaker: ["shaker", "shakers"],
  conga: ["conga", "congas", "bongo", "bongos"],
  tambourine: ["tambourine"],
  cowbell: ["cowbell"],
  "808": ["808", "808s"],
  sub: ["sub bass", "subs"],
  reese: ["reese"],
  growl: ["growl", "growls", "wobble", "wobbles"],
  lead: ["lead", "leads"],
  pluck: ["pluck", "plucks"],
  pad: ["pad", "pads"],
  arp: ["arp", "arps", "arpeggio"],
  chord: ["chord", "chords"],
  stab: ["stab", "stabs"],
  piano: ["piano", "pianos", "rhodes"],
  organ: ["organ"],
  guitar: ["guitar", "guitars"],
  strings: ["strings", "violin", "cello"],
  brass: ["brass", "horns", "trumpet", "sax"],
  bell: ["bell", "bells"],
  "vocal chop": ["vocal chop", "vocal chops", "vox chop", "chops"],
  "vocal phrase": ["vocal phrase", "phrases", "adlib", "adlibs", "hook"],
  choir: ["choir"],
  riser: ["riser", "risers", "uplifter", "build up", "buildup"],
  downlifter: ["downlifter", "downlifters"],
  impact: ["impact", "impacts", "boom"],
  sweep: ["sweep", "sweeps", "whoosh"],
  texture: ["texture", "textures", "atmos", "atmosphere", "ambience", "drone"],
  foley: ["foley"],
  reverse: ["reverse", "reversed"],
  glitch: ["glitch", "stutter"],
};

const GENRE_ALIASES: Record<string, string[]> = {
  "Future Bass": ["future bass"],
  "Melodic Dubstep": ["melodic dubstep"],
  Dubstep: ["dubstep", "riddim"],
  "Melodic Bass": ["melodic bass", "color bass"],
  "Drum & Bass": ["drum and bass", "drum & bass", "dnb", "neurofunk"],
  "Deep House": ["deep house"],
  "Tech House": ["tech house"],
  "Afro House": ["afro house"],
  Techno: ["techno"],
  Trance: ["trance"],
  Trap: ["trap"],
  "Hip Hop": ["hip hop", "hiphop", "boom bap"],
  Drill: ["drill"],
  "Lo-fi": ["lofi", "lo-fi", "lo fi"],
  Synthwave: ["synthwave", "retrowave", "outrun"],
  Disco: ["disco", "nu disco"],
  Cinematic: ["cinematic", "trailer", "orchestral"],
  Afrobeats: ["afrobeats", "amapiano"],
  Phonk: ["phonk"],
  Hardstyle: ["hardstyle"],
};

/** "vocal chop" → "Vocal chop", "hi-hat" → "Hi-hat", "808" → "808". */
export function typeLabel(type: string) {
  return type.charAt(0).toUpperCase() + type.slice(1);
}

function phraseRe(phrase: string) {
  const escaped = phrase.replace(/[.*+?^${}()|[\]\\]/g, "\\$&").replace(/\s+/g, "\\s+");
  return new RegExp(`(^|\\s)${escaped}(?=\\s|$)`, "i");
}

const TYPE_PHRASES = Object.entries(TYPE_ALIASES)
  .flatMap(([type, aliases]) => aliases.map((alias) => ({ type, alias })))
  .sort((a, b) => b.alias.length - a.alias.length);
const GENRE_PHRASES = Object.entries(GENRE_ALIASES)
  .flatMap(([genre, aliases]) => aliases.map((alias) => ({ genre, alias })))
  .sort((a, b) => b.alias.length - a.alias.length);

/**
 * Take sound types and one genre out of free text: "dark 808 future bass" →
 * types ["808"], genre "Future Bass", rest "dark". Longest phrases first.
 */
export function extractSoundWords(input: string): { text: string; types: string[]; genre?: string; genrePhrase?: string; recognised: string[] } {
  let text = ` ${input} `;
  const types: string[] = [];
  const recognised: string[] = [];
  let genre: string | undefined;
  let genrePhrase: string | undefined;
  for (const { genre: g, alias } of GENRE_PHRASES) {
    if (genre) break;
    const re = phraseRe(alias);
    if (re.test(text)) {
      genre = g;
      genrePhrase = alias;
      recognised.push(g);
      text = text.replace(re, " ");
    }
  }
  for (const { type, alias } of TYPE_PHRASES) {
    const re = phraseRe(alias);
    if (!types.includes(type) && re.test(text)) {
      types.push(type);
      recognised.push(typeLabel(type));
      text = text.replace(re, " ");
    }
  }
  return { text: text.replace(/\s+/g, " ").trim(), types, genre, genrePhrase, recognised };
}
