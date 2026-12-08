/**
 * Small original marks for the preset plugins. These are abstract glyphs drawn
 * for R9 CLOUD — a wavetable, an analog sweep, a step grid, a knob — not the
 * products' trademarked logos, so they are safe to ship and read at a glance in
 * the preset list.
 */

type Props = { plugin?: string; size?: number };

function Wrap({ size = 20, tint, children }: { size?: number; tint: string; children: React.ReactNode }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" aria-hidden="true" className="plugin-icon" style={{ color: tint }}>
      <rect x="1.5" y="1.5" width="21" height="21" rx="6" fill="currentColor" fillOpacity="0.14" stroke="currentColor" strokeOpacity="0.5" />
      {children}
    </svg>
  );
}

/** Serum — a wavetable: two stacked waves reading front-to-back. */
function Wavetable() {
  return (
    <g stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" fill="none">
      <path d="M5 14c2-4 3-4 4-1s2 3 3 .5 2-4 3-1 1.5 2 1 2" opacity="0.55" />
      <path d="M5 11c2-4 3-4 4-1s2 3 3 .5 2-4 3-1 1.5 2 1 2" />
    </g>
  );
}

/** Sylenth1 — an analog saw sweeping down through a filter. */
function AnalogSweep() {
  return (
    <g stroke="currentColor" strokeLinecap="round" strokeLinejoin="round" fill="none">
      <path d="M5 15l3-7 3 7 3-7 3 7" strokeWidth="1.6" />
      <path d="M5 18h14" strokeWidth="1.3" opacity="0.4" />
    </g>
  );
}

/** FL Studio — a step sequencer grid with the first step lit. */
function StepGrid() {
  const dots: [number, number][] = [
    [8, 9], [12, 9], [16, 9],
    [8, 13], [12, 13], [16, 13],
    [8, 17], [12, 17], [16, 17],
  ];
  return (
    <g fill="currentColor">
      {dots.map(([x, y], i) => (
        <circle key={i} cx={x} cy={y} r="1.5" fillOpacity={i === 0 ? 1 : 0.4} />
      ))}
    </g>
  );
}

/** Any other preset — a knob with a pointer. */
function Knob() {
  return (
    <g stroke="currentColor" fill="none" strokeLinecap="round">
      <circle cx="12" cy="12" r="4.5" strokeWidth="1.5" />
      <path d="M12 8.5V11" strokeWidth="1.6" />
    </g>
  );
}

const MARKS: Record<string, { tint: string; mark: () => React.ReactNode }> = {
  serum: { tint: "#7c5cff", mark: Wavetable },
  sylenth1: { tint: "#f5a524", mark: AnalogSweep },
  "fl-studio": { tint: "#f24e4e", mark: StepGrid },
};

export function PluginIcon({ plugin, size }: Props) {
  const entry = MARKS[plugin ?? ""] ?? { tint: "#58b7a8", mark: Knob };
  return <Wrap size={size} tint={entry.tint}>{entry.mark()}</Wrap>;
}
