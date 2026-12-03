import { QUALITIES, pcName } from "../../../lib/chords/theory";
import { t } from "../../../lib/i18n";
import { chordName, type ChordSpan, type SongKey } from "./songChart";

const WHITE = [0, 2, 4, 5, 7, 9, 11];
const BLACK = [1, 3, 6, 8, 10];
const KEYS = 25; // C to C, two octaves
const W = 20; // white key width in the viewBox

/** x of a key's left edge, and whether it is black. */
function place(n: number): { x: number; black: boolean } {
  const octave = Math.floor(n / 12);
  const pc = n % 12;
  if (BLACK.includes(pc)) {
    const below = WHITE.indexOf(pc - 1);
    return { x: (octave * 7 + below + 1) * W - W * 0.3, black: true };
  }
  return { x: (octave * 7 + WHITE.indexOf(pc)) * W, black: false };
}

/** The chord in close position from its root, folded into two octaves; a
 *  different bass note sits below it. */
export function chordKeys(span: Pick<ChordSpan, "root" | "quality" | "bass">): { notes: number[]; bass: number | null } {
  if (span.root == null) return { notes: [], bass: null };
  const quality = span.quality && span.quality in QUALITIES ? span.quality : "maj";
  const intervals = [...QUALITIES[quality][0]].sort((a, b) => a - b);
  const start = span.bass != null && span.bass !== span.root ? span.root + 12 : span.root;
  const notes = intervals.map((i) => {
    let n = start + (i < intervals[0] ? i + 12 : i);
    while (n >= KEYS) n -= 12;
    return n;
  });
  const bass = span.bass != null && span.bass !== span.root ? span.bass : null;
  return { notes: [...new Set(notes)].sort((a, b) => a - b), bass };
}

/** A two-octave keyboard: the chord's keys lit with their names, the key's
 *  scale marked with small dots. */
export function ChordKeys({ span, songKey, flats, caption }: { span: ChordSpan | null; songKey: SongKey | null; flats: boolean; caption: string }) {
  const { notes, bass } = span ? chordKeys(span) : { notes: [], bass: null };
  const lit = new Set(notes);
  if (bass != null) lit.add(bass);
  const scale = new Set<number>();
  if (songKey) {
    const steps = songKey.mode === "major" ? [0, 2, 4, 5, 7, 9, 11] : [0, 2, 3, 5, 7, 8, 10];
    for (const s of steps) scale.add((songKey.tonic + s) % 12);
  }
  const keys = Array.from({ length: KEYS }, (_, n) => ({ n, ...place(n) }));
  const whiteCount = keys.filter((k) => !k.black).length;
  const name = span ? chordName(span, flats) : "";
  const tones = span && span.root != null ? [...(bass != null ? [bass] : []), ...notes].map((n) => pcName(n, flats)) : [];
  return (
    <figure className="song-keys">
      <figcaption>
        <strong>{name || "–"}</strong>
        <span>{tones.length ? tones.join(" · ") : t("No chord")}</span>
        <small>{caption}</small>
      </figcaption>
      <svg viewBox={`0 0 ${whiteCount * W} 92`} role="img" aria-label={name ? `${name}: ${tones.join(", ")}` : t("No chord")}>
        {keys
          .filter((k) => !k.black)
          .map((k) => (
            <g key={k.n}>
              <rect x={k.x + 0.5} y={0.5} width={W - 1} height={90} rx={3} className={`key-white ${lit.has(k.n) ? (k.n === bass ? "is-bass" : "is-on") : ""}`} />
              {lit.has(k.n) && (
                <text x={k.x + W / 2} y={80} className="key-label">
                  {pcName(k.n, flats)}
                </text>
              )}
              {!lit.has(k.n) && scale.has(k.n % 12) && <circle cx={k.x + W / 2} cy={80} r={1.8} className="key-scale" />}
            </g>
          ))}
        {keys
          .filter((k) => k.black)
          .map((k) => (
            <g key={k.n}>
              <rect x={k.x} y={0} width={W * 0.6} height={56} rx={2} className={`key-black ${lit.has(k.n) ? (k.n === bass ? "is-bass" : "is-on") : ""}`} />
              {lit.has(k.n) && (
                <text x={k.x + W * 0.3} y={48} className="key-label is-small">
                  {pcName(k.n, flats)}
                </text>
              )}
              {!lit.has(k.n) && scale.has(k.n % 12) && <circle cx={k.x + W * 0.3} cy={48} r={1.6} className="key-scale is-dark" />}
            </g>
          ))}
      </svg>
    </figure>
  );
}
