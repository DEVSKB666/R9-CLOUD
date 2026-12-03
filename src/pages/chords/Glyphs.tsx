/** Small drawings of what a choice sounds like: one bar of a rhythm as note
 *  blocks, or where the chord changes within two bars. 16 steps per bar. */

const RHYTHM_HITS: Record<string, [number, number, number?][]> = {
  // [step, length in steps, row (0 = top)]
  Sustain: [[0, 16]],
  "Follow bass": [[0, 3], [6, 2], [10, 5]],
  Stabs: [[0, 2], [4, 2], [8, 2], [12, 2]],
  Offbeat: [[2, 1.6], [6, 1.6], [10, 1.6], [14, 1.6]],
  "Pulse 1/8": [0, 2, 4, 6, 8, 10, 12, 14].map((s) => [s, 1.6] as [number, number]),
  Arp: [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15].map((s) => [s, 0.9, [2, 1, 0, 1][s % 4]] as [number, number, number]),
  "Sam Cha": [[2, 1], [6, 1], [10, 1], [14, 1]],
};

export function RhythmGlyph({ rhythm }: { rhythm: string }) {
  const hits = RHYTHM_HITS[rhythm] ?? RHYTHM_HITS.Sustain;
  const stacked = rhythm !== "Arp";
  return (
    <svg className="chords-glyph" viewBox="0 0 32 12" width={32} height={12} aria-hidden="true">
      {[4, 8, 12].map((s) => (
        <line key={s} x1={s * 2} x2={s * 2} y1={0} y2={12} className="chords-glyph-beat" />
      ))}
      {hits.flatMap(([step, length, row = 0], i) =>
        (stacked ? [0, 1, 2] : [row]).map((r) => <rect key={`${i}-${r}`} x={step * 2} y={r * 4 + 0.5} width={Math.max(1, length * 2 - 0.6)} height={3} rx={0.8} />),
      )}
    </svg>
  );
}

const CHANGE_BLOCKS: Record<string, number[]> = {
  // block lengths in steps over two bars (32 steps)
  auto: [12, 4, 10, 6],
  note: [4, 4, 4, 4, 4, 4, 4, 4],
  beat: [4, 4, 4, 4, 4, 4, 4, 4],
  "2beats": [8, 8, 8, 8],
  bar: [16, 16],
  "2bars": [32],
};

export function ChangeGlyph({ change }: { change: string }) {
  const blocks = CHANGE_BLOCKS[change] ?? CHANGE_BLOCKS.auto;
  let x = 0;
  return (
    <svg className="chords-glyph" viewBox="0 0 32 12" width={32} height={12} aria-hidden="true">
      {blocks.map((length, i) => {
        const rect = <rect key={i} x={x + 0.4} y={[3, 1, 5, 2][i % 4]} width={length - 0.8} height={6} rx={1.2} className={i % 2 ? "is-alt" : ""} />;
        x += length;
        return rect;
      })}
    </svg>
  );
}

/** FL Studio's mark when its own app icon cannot be read: a generic fruit-free
 *  piano-roll badge, never the trademark logo. */
export function DawBadge() {
  return (
    <svg viewBox="0 0 32 32" width={32} height={32} aria-hidden="true" className="fl-daw-badge">
      <rect x={1} y={1} width={30} height={30} rx={8} />
      <g>
        <rect x={7} y={9} width={9} height={3} rx={1} />
        <rect x={13} y={14.5} width={12} height={3} rx={1} />
        <rect x={9} y={20} width={7} height={3} rx={1} />
        <rect x={18} y={20} width={6} height={3} rx={1} />
      </g>
    </svg>
  );
}
