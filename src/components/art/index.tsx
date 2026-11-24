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
export function SynthGlyph({ size = 20, ...p }: P) {
  return (
    <svg viewBox="0 0 24 24" {...base(size, p)}>
      <rect x="3" y="6" width="18" height="12" rx="2" />
      <path d="M7 18v-5M11 18v-5M15 18v-5M19 18v-5" />
      <circle cx="8" cy="9.4" r="1" />
      <circle cx="12" cy="9.4" r="1" />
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

const glyphs: [RegExp, (p: P) => ReactElement][] = [
  [/drum|kick|snare|hat|perc|clap|tom|cymbal|loop/i, DrumGlyph],
  [/bass|808|sub/i, BassGlyph],
  [/synth|pad|lead|arp|pluck/i, SynthGlyph],
  [/vocal|vox|voice|chant/i, VocalGlyph],
  [/fx|riser|impact|sweep|noise|texture|foley/i, FxGlyph],
  [/key|piano|rhodes|organ|chord/i, KeysGlyph],
];
/** Pick a glyph by category/instrument name. */
export function CategoryGlyph({ name, ...p }: P & { name?: string }) {
  const match = glyphs.find(([re]) => name && re.test(name));
  const Glyph = match ? match[1] : FxGlyph;
  return <Glyph {...p} />;
}
