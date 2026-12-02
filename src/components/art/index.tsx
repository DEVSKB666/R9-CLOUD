// Hand-drawn SampleVault artwork. Everything strokes/fills with currentColor or tokens
// so it follows the theme.
import type { ReactElement, SVGProps } from "react";

type P = SVGProps<SVGSVGElement> & { size?: number };
const base = (size = 24, p: P) => ({
  width: size,
  height: size,
  fill: "none",
  stroke: "currentColor",
  strokeWidth: 1.6,
  strokeLinecap: "round" as const,
  strokeLinejoin: "round" as const,
  "aria-hidden": true,
  ...p,
});

/** Vault door made of waveform rings. */
export function LogoMark({ size = 28, ...p }: P) {
  return (
    <svg viewBox="0 0 32 32" {...base(size, p)} strokeWidth={1.8}>
      <defs>
        <linearGradient id="sv-logo" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stopColor="var(--signal, #FFB23F)" />
          <stop offset="1" stopColor="var(--pulse, #7CF0D6)" />
        </linearGradient>
      </defs>
      <circle cx="16" cy="16" r="13" stroke="url(#sv-logo)" />
      <circle cx="16" cy="16" r="8.5" strokeDasharray="2.4 2.2" opacity=".7" />
      <path d="M11 16h1.4l1.1-3.4 2 7 1.6-5 1 1.4H21" stroke="url(#sv-logo)" strokeWidth={2} />
      <path d="M16 3v2.4M16 26.6V29M3 16h2.4M26.6 16H29" opacity=".55" />
    </svg>
  );
}

/** Animated equalizer bars shown on the playing row. */
export function EqBars({ size = 16, playing = true, ...p }: P & { playing?: boolean }) {
  return (
    <svg viewBox="0 0 16 16" width={size} height={size} aria-hidden="true" className={`eq-bars ${playing ? "is-playing" : ""}`} {...p}>
      {[2, 6, 10, 14].map((x, i) => (
        <rect key={x} x={x - 1.1} y="3" width="2.2" height="10" rx="1.1" fill="currentColor" style={{ animationDelay: `${i * -0.23}s` }} />
      ))}
    </svg>
  );
}

/** Empty crate: no sounds / no favorites yet. */
export function EmptyCrate({ size = 120, ...p }: P) {
  return (
    <svg viewBox="0 0 120 96" {...base(size, p)} height={(size * 96) / 120} className="art-empty">
      <path d="M18 40 60 24l42 16-42 16z" opacity=".5" />
      <path d="M18 40v30l42 16V56" />
      <path d="M102 40v30L60 86" />
      <path d="M30 62v8M42 66v10M78 66v10M90 62v8" opacity=".45" />
      <path className="art-float" d="M48 18c3-6 6-6 9 0s6 6 9 0 6-6 9 0" stroke="var(--signal)" strokeWidth={2} />
      <circle className="art-float art-float-2" cx="40" cy="12" r="2" fill="var(--pulse)" stroke="none" />
      <circle className="art-float art-float-3" cx="84" cy="14" r="1.5" fill="var(--signal)" stroke="none" />
    </svg>
  );
}

/** Unplugged cable: offline / error. */
export function UnpluggedCable({ size = 120, ...p }: P) {
  return (
    <svg viewBox="0 0 120 80" {...base(size, p)} height={(size * 80) / 120} className="art-empty">
      <path d="M6 58c14 0 18-18 30-18h10" />
      <rect x="46" y="32" width="14" height="16" rx="3" />
      <path d="M60 36h6M60 44h6" />
      <path d="M114 22c-14 0-18 18-30 18H74" />
      <rect x="74" y="32" width="12" height="16" rx="3" />
      <path className="art-spark" d="M66 24l2-6M70 26l5-4M64 56l-2 6M70 54l5 4" stroke="var(--signal)" strokeWidth={2} />
    </svg>
  );
}

/** Lens over a waveform: no search results. */
export function SearchWave({ size = 120, ...p }: P) {
  return (
    <svg viewBox="0 0 120 80" {...base(size, p)} height={(size * 80) / 120} className="art-empty">
      <path d="M4 44h10l4-10 6 22 6-30 6 34 6-20 4 4h8" opacity=".45" />
      <circle cx="74" cy="36" r="18" stroke="var(--signal)" strokeWidth={2} />
      <path d="M62 38h4l3-7 4 12 4-9 2 4h6" stroke="var(--pulse)" strokeWidth={1.8} />
      <path d="M87 49l17 17" strokeWidth={3} />
    </svg>
  );
}

/* Category glyphs ---------------------------------------------------------- */
export function DrumGlyph({ size = 20, ...p }: P) {
  return (
    <svg viewBox="0 0 24 24" {...base(size, p)}>
      <ellipse cx="12" cy="9" rx="8" ry="3" />
      <path d="M4 9v7c0 1.7 3.6 3 8 3s8-1.3 8-3V9M8 11.6v7M16 11.6v7" />
      <path d="M15 3l4 4M9 3 5 7" />
    </svg>
  );
}
export function BassGlyph({ size = 20, ...p }: P) {
  return (
    <svg viewBox="0 0 24 24" {...base(size, p)}>
      <path d="M3 14c2.5 0 2.5-6 5-6s2.5 10 5 10 2.5-12 5-12 1.5 4 3 4" />
    </svg>
  );
}
export function VocalGlyph({ size = 20, ...p }: P) {
  return (
    <svg viewBox="0 0 24 24" {...base(size, p)}>
      <rect x="9" y="3" width="6" height="11" rx="3" />
      <path d="M5.5 11a6.5 6.5 0 0 0 13 0M12 17.5V21M9 21h6" />
    </svg>
  );
}
export function FxGlyph({ size = 20, ...p }: P) {
  return (
    <svg viewBox="0 0 24 24" {...base(size, p)}>
      <path d="M12 3v3M12 18v3M3 12h3M18 12h3M5.6 5.6l2.1 2.1M16.3 16.3l2.1 2.1M5.6 18.4l2.1-2.1M16.3 7.7l2.1-2.1" />
      <circle cx="12" cy="12" r="3" />
    </svg>
  );
}
export function KeysGlyph({ size = 20, ...p }: P) {
  return (
    <svg viewBox="0 0 24 24" {...base(size, p)}>
      <rect x="3" y="5" width="18" height="14" rx="2" />
      <path d="M8 19V5M13 19V5M18 19V5" opacity=".5" />
      <path d="M6.5 5v7M11 5v7M15.5 5v7" strokeWidth={2.6} />
    </svg>
  );
}

/* Stems ------------------------------------------------------------------- */
const STEM_GLYPHS: Record<string, (p: P) => ReactElement> = {
  drums: DrumGlyph,
  bass: BassGlyph,
  instruments: KeysGlyph,
  vocals: VocalGlyph,
  residual: FxGlyph,
};
export function StemGlyph({ stem, ...p }: P & { stem: string }) {
  const Glyph = STEM_GLYPHS[stem] ?? FxGlyph;
  return <Glyph {...p} />;
}

/** One mixed waveform enters a glass prism and leaves as four coloured stems. */
export function SplitPrism({ size = 320, ...p }: P) {
  // Output lines fan from the prism's right face to the four stem lanes.
  const lanes = [
    { y: 26, color: "var(--stem-drums, #ffb23f)", d: "M196 62 C 222 50, 236 26, 262 26" },
    { y: 54, color: "var(--stem-bass, #a79bff)", d: "M200 68 C 226 64, 240 54, 262 54" },
    { y: 86, color: "var(--stem-instruments, #7cf0d6)", d: "M200 76 C 226 80, 240 86, 262 86" },
    { y: 114, color: "var(--stem-vocals, #ff8fc7)", d: "M196 82 C 222 92, 236 114, 262 114" },
  ];
  const wave = (y: number, seed: number) => {
    let d = `M266 ${y}`;
    for (let i = 0; i < 9; i++) {
      const x = 270 + i * 5.4;
      const a = 3 + ((i * (seed + 3)) % 5) * 1.6;
      d += ` L${x.toFixed(1)} ${y - a} L${(x + 2.7).toFixed(1)} ${y + a}`;
    }
    return d;
  };
  return (
    <svg
      viewBox="0 0 330 140"
      width={size}
      height={(size * 140) / 330}
      fill="none"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      className="art-prism"
      {...p}
    >
      <defs>
        <linearGradient id="prism-glass" x1="150" y1="30" x2="205" y2="112" gradientUnits="userSpaceOnUse">
          <stop offset="0" stopColor="#f4f2ff" stopOpacity=".28" />
          <stop offset=".55" stopColor="#a79bff" stopOpacity=".12" />
          <stop offset="1" stopColor="#7cf0d6" stopOpacity=".2" />
        </linearGradient>
        <linearGradient id="prism-beam" x1="0" y1="0" x2="1" y2="0">
          <stop offset="0" stopColor="#f4f2ff" stopOpacity="0" />
          <stop offset=".35" stopColor="#f4f2ff" stopOpacity=".9" />
          <stop offset="1" stopColor="#f4f2ff" />
        </linearGradient>
      </defs>
      {/* Incoming mixed waveform */}
      <path
        className="art-prism-in"
        d="M6 72 L18 72 L22 58 L27 88 L32 50 L37 94 L42 62 L47 84 L52 54 L57 90 L62 66 L67 80 L72 60 L77 86 L82 68 L87 76 L92 64 L97 80 L102 70 L120 72 L156 72"
        stroke="url(#prism-beam)"
        strokeWidth="2"
      />
      {/* Prism */}
      <path d="M176 26 L210 108 L142 108 Z" fill="url(#prism-glass)" stroke="#f4f2ff" strokeOpacity=".55" strokeWidth="1.4" />
      <path d="M176 26 L168 108" stroke="#f4f2ff" strokeOpacity=".18" strokeWidth="1" />
      <path d="M160 74 L196 70" stroke="#f4f2ff" strokeOpacity=".35" strokeWidth="1" strokeDasharray="2 3" />
      {/* Fan-out and stem waves */}
      {lanes.map((lane, i) => (
        <g key={lane.y} stroke={lane.color}>
          <path className="art-prism-out" d={lane.d} strokeWidth="1.8" style={{ animationDelay: `${-i * 0.35}s` }} />
          <path d={wave(lane.y, i)} strokeWidth="1.6" />
          <circle cx="262" cy={lane.y} r="2.2" fill={lane.color} stroke="none" />
        </g>
      ))}
    </svg>
  );
}

/** A walking bassline (teal) with chord stacks growing out of it (amber):
 *  the Chords page's mark, drawn in the same line language as SplitPrism. */
export function ChordBloom({ size = 320, ...p }: P) {
  // Bass notes along the floor; each chord stands on its bass note.
  const steps = [
    { x: 26, y: 112, w: 50, stack: [86, 74, 62] },
    { x: 92, y: 118, w: 50, stack: [92, 80, 66] },
    { x: 158, y: 106, w: 50, stack: [80, 70, 58, 46] },
    { x: 224, y: 114, w: 50, stack: [88, 76, 64] },
  ];
  return (
    <svg
      viewBox="0 0 330 140"
      width={size}
      height={(size * 140) / 330}
      fill="none"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      className="art-bloom"
      {...p}
    >
      <defs>
        <linearGradient id="bloom-key" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#ffb23f" stopOpacity=".95" />
          <stop offset="1" stopColor="#ffb23f" stopOpacity=".35" />
        </linearGradient>
      </defs>
      {/* Bar lines */}
      {[18, 84, 150, 216, 282].map((x) => (
        <path key={x} d={`M${x} 18 L${x} 128`} stroke="#c9c4e8" strokeOpacity=".12" strokeWidth="1" />
      ))}
      {/* Bassline */}
      <path
        className="art-bloom-bass"
        d="M18 112 L26 112 L76 112 L92 118 L142 118 L158 106 L208 106 L224 114 L274 114 L300 110"
        stroke="var(--pulse, #7cf0d6)"
        strokeWidth="2.2"
      />
      {steps.map((s, i) => (
        <g key={s.x}>
          <rect x={s.x} y={s.y - 3} width={s.w} height="6" rx="3" fill="var(--pulse, #7cf0d6)" opacity=".9" />
          {/* Rising link from bass note to its chord */}
          <path
            className="art-bloom-rise"
            d={`M${s.x + 8} ${s.y - 6} L${s.x + 8} ${s.stack[0] + 6}`}
            stroke="#ffb23f"
            strokeOpacity=".5"
            strokeWidth="1.2"
            style={{ animationDelay: `${-i * 0.4}s` }}
          />
          {s.stack.map((y, j) => (
            <rect key={y} x={s.x + 4} y={y - 3.5} width={s.w - 8 - j * 3} height="7" rx="3.5" fill="url(#bloom-key)" opacity={1 - j * 0.12} />
          ))}
        </g>
      ))}
    </svg>
  );
}
