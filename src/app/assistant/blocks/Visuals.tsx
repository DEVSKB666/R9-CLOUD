/**
 * Pictures the assistant's cards draw from real results: a piano with the
 * scale lit, the Camelot wheel turned to the key, and a pulse that beats at
 * the real tempo. All are SVG, sized by their viewBox, labelled for screen
 * readers, and still when motion is reduced.
 */
import { useId } from "react";
import { motion } from "motion/react";
import { useEffects } from "../../../motion/EffectsProvider";
import { t } from "../../../lib/i18n";
import { fromCamelot, keyLabel, type Camelot } from "../../../lib/music/theory";
import { pcName } from "../../../lib/chords/theory";

const WHITE = [0, 2, 4, 5, 7, 9, 11];
const BLACK = [1, 3, 6, 8, 10];

/**
 * The assistant's mark: the app's evening sun over the sea. While it works
 * the waves move and the sun rises with it, `height` 0 (setting) to 1.
 */
export function SunMark({ size = 34, height = 1, moving = false }: { size?: number; height?: number; moving?: boolean }) {
  const id = useId();
  const wave = "q5 -3 10 0 t10 0 t10 0 t10 0 t10 0 t10 0 t10 0 V42 H-20Z";
  return (
    <svg className="assist-sun" data-moving={moving} width={size} height={size} viewBox="0 0 40 40" aria-hidden="true">
      <defs>
        <clipPath id={`${id}c`}><circle cx="20" cy="20" r="20" /></clipPath>
        <linearGradient id={`${id}s`} x2="0" y2="1"><stop offset="0" className="is-sky" /><stop offset=".72" className="is-glow" /></linearGradient>
        <mask id={`${id}m`}><rect width="40" height="40" fill="#fff" />{[18, 21.4, 24.4].map((y, n) => <rect key={y} y={y} width="40" height={1 + n * 0.45} fill="#000" />)}</mask>
      </defs>
      <g clipPath={`url(#${id}c)`}>
        <rect width="40" height="40" fill={`url(#${id}s)`} />
        <g className="assist-sun-disc" style={{ transform: `translateY(${(1 - height) * 12}px)` }}><circle cx="20" cy="18" r="10.5" mask={`url(#${id}m)`} /></g>
        <path className="assist-wave is-far" d={`M-20 27 ${wave}`} />
        <path className="assist-wave" d={`M-20 31.5 ${wave}`} />
      </g>
    </svg>
  );
}

/** Two octaves from C with the given pitch classes lit; the tonic is marked. */
export function ScaleKeys({ pcs, tonic, flats, label }: { pcs: number[]; tonic: number; flats: boolean; label: string }) {
  const W = 18;
  const lit = new Set(pcs.map((p) => ((p % 12) + 12) % 12));
  const whites = Array.from({ length: 14 }, (_, i) => ({ i, pc: WHITE[i % 7]! }));
  const blacks = Array.from({ length: 2 }, (_, o) => BLACK.map((pc) => ({ o, pc }))).flat();
  const blackX = (o: number, pc: number) => (o * 7 + WHITE.indexOf(pc - 1) + 1) * W - W * 0.32;
  return (
    <svg className="assist-keys" viewBox={`0 0 ${14 * W} 74`} role="img" aria-label={label}>
      {whites.map(({ i, pc }) => (
        <g key={`w${i}`}>
          <rect x={i * W + 0.5} y={0.5} width={W - 1} height={72} rx={3} className={lit.has(pc) ? (pc === tonic ? "is-tonic" : "is-lit") : "is-white"} />
          {lit.has(pc) && i < 7 && <text x={i * W + W / 2} y={64} textAnchor="middle">{pcName(pc, flats)}</text>}
        </g>
      ))}
      {blacks.map(({ o, pc }) => (
        <rect key={`b${o}${pc}`} x={blackX(o, pc)} y={0.5} width={W * 0.64} height={44} rx={2} className={lit.has(pc) ? (pc === tonic ? "is-tonic" : "is-lit") : "is-black"} />
      ))}
    </svg>
  );
}

/** The Camelot wheel: 12 numbers round, minor (A) inside, major (B) outside. It turns to the key. */
export function CamelotWheel({ at, mixes }: { at: Camelot; mixes: string[] }) {
  const { level } = useEffects();
  const size = 220;
  const c = size / 2;
  const ring = (letter: "A" | "B") => (letter === "B" ? [74, 104] : [44, 72]);
  const angle = (n: number) => ((n - 1) / 12) * Math.PI * 2;
  const arc = (n: number, letter: "A" | "B") => {
    const [r0, r1] = ring(letter);
    const a0 = angle(n) - Math.PI / 12 - Math.PI / 2;
    const a1 = angle(n) + Math.PI / 12 - Math.PI / 2;
    const p = (r: number, a: number) => `${c + r * Math.cos(a)} ${c + r * Math.sin(a)}`;
    return `M${p(r0, a0)} L${p(r1, a0)} A${r1} ${r1} 0 0 1 ${p(r1, a1)} L${p(r0, a1)} A${r0} ${r0} 0 0 0 ${p(r0, a0)}Z`;
  };
  const here = `${at.number}${at.letter}`;
  // Turn so the key sits at the top.
  const turn = -((at.number - 1) / 12) * 360;
  const label = `${t("Camelot wheel")}: ${here}. ${t("Mixes with")} ${mixes.filter((m) => m !== here).join(", ")}`;
  return (
    <svg className="assist-wheel" viewBox={`0 0 ${size} ${size}`} role="img" aria-label={label}>
      <motion.g
        style={{ originX: "50%", originY: "50%" }}
        initial={level === "off" ? false : { rotate: turn + 90 }}
        animate={{ rotate: turn }}
        transition={level === "off" ? { duration: 0 } : { type: "spring", stiffness: 90, damping: 18 }}
      >
        {(["A", "B"] as const).flatMap((letter) =>
          Array.from({ length: 12 }, (_, i) => {
            const n = i + 1;
            const code = `${n}${letter}`;
            const state = code === here ? "is-here" : mixes.includes(code) ? "is-mix" : "";
            const [r0, r1] = ring(letter);
            const a = angle(n) - Math.PI / 2;
            const r = (r0 + r1) / 2;
            const key = fromCamelot(n, letter);
            return (
              <g key={code} className={`assist-wheel-cell ${state}`}>
                <path d={arc(n, letter)} />
                <text x={c + r * Math.cos(a)} y={c + r * Math.sin(a)} textAnchor="middle" dominantBaseline="central" transform={`rotate(${-turn} ${c + r * Math.cos(a)} ${c + r * Math.sin(a)})`}>
                  {code}
                </text>
                <title>{key ? keyLabel(key) : code}</title>
              </g>
            );
          }),
        )}
      </motion.g>
      <circle cx={c} cy={c} r={40} className="assist-wheel-hub" />
      <text x={c} y={c} textAnchor="middle" dominantBaseline="central" className="assist-wheel-code">{here}</text>
    </svg>
  );
}

/** A dot that beats at the real tempo, with the downbeat brighter. Still when motion is reduced. */
export function TempoPulse({ bpm }: { bpm: number }) {
  const { level } = useEffects();
  const beat = 60 / bpm;
  const still = level === "off";
  return (
    <div className="assist-pulse" role="img" aria-label={`${Math.round(bpm * 10) / 10} BPM`}>
      {[0, 1, 2, 3].map((i) => (
        <motion.span
          key={i}
          className={i === 0 ? "is-down" : ""}
          animate={still ? undefined : { scale: [1, 1.45, 1], opacity: [0.45, 1, 0.45] }}
          transition={still ? undefined : { duration: beat * 4, times: [i / 4, i / 4 + 0.06, i / 4 + 0.22].map((x) => Math.min(1, x)), repeat: Infinity, ease: "easeOut" }}
        />
      ))}
    </div>
  );
}

/** A level meter: integrated loudness on a -30..0 LUFS scale, and the peak. */
export function LoudnessMeter({ lufs, peakDb }: { lufs: number | null; peakDb: number | null }) {
  const pos = (v: number) => `${Math.max(0, Math.min(100, ((v + 30) / 30) * 100))}%`;
  return (
    <div className="assist-meter" role="img" aria-label={`${lufs ?? "?"} LUFS, peak ${peakDb ?? "?"} dB`}>
      <div className="assist-meter-track">
        {lufs != null && <span className="assist-meter-fill" style={{ width: pos(lufs) }} />}
        {peakDb != null && <span className="assist-meter-peak" style={{ left: pos(peakDb) }} />}
        {[-24, -18, -14, -9, -6, 0].map((m) => <i key={m} style={{ left: pos(m) }} />)}
      </div>
      <div className="assist-meter-scale" aria-hidden="true">
        {[-24, -14, -6, 0].map((m) => <span key={m} style={{ left: pos(m) }}>{m}</span>)}
      </div>
    </div>
  );
}

/** A ring that fills while a preview plays. */
export function ProgressRing({ value, size = 44 }: { value: number; size?: number }) {
  const r = size / 2 - 3;
  const length = 2 * Math.PI * r;
  return (
    <svg className="assist-ring" width={size} height={size} viewBox={`0 0 ${size} ${size}`} aria-hidden="true">
      <circle cx={size / 2} cy={size / 2} r={r} className="assist-ring-track" />
      <circle cx={size / 2} cy={size / 2} r={r} className="assist-ring-value" strokeDasharray={length} strokeDashoffset={length * (1 - Math.max(0, Math.min(1, value)))} transform={`rotate(-90 ${size / 2} ${size / 2})`} />
    </svg>
  );
}
