import { useMemo } from "react";
import type { Result } from "../../lib/chords/engine";
import { t } from "../../lib/i18n";

/**
 * The page's centrepiece: the real result as a piano roll. The bass sits at the
 * bottom (teal), the generated chords grow above it (amber), and each chord's
 * symbol is set large over the bars it covers.
 */
export function ChordRoll({ result, progress }: { result: Result; progress: number }) {
  const view = useMemo(() => {
    const ticks = Math.max(
      result.timing.bar,
      ...result.bass.map(([, t, l]) => t + l),
      ...result.events.map((e) => e.time + e.length),
    );
    const bars = Math.ceil(ticks / result.timing.bar - 1e-6);
    const total = bars * result.timing.bar;
    const pitches = [...result.bass.map(([p]) => p), ...result.events.map((e) => e.pitch)];
    const low = Math.min(...pitches, 36) - 2;
    const high = Math.max(...pitches, 72) + 2;
    const labels = result.names.map(([time, name], i) => {
      const next = i + 1 < result.names.length ? result.names[i + 1][0] : total;
      return { time, name, width: (next - time) / total };
    });
    return { total, bars, low, high, labels };
  }, [result]);

  const { total, bars, low, high, labels } = view;
  const rows = high - low;
  const y = (pitch: number) => high - pitch - 1;
  // Re-key the chord layer when the harmony changes, so it grows in again.
  const signature = result.symbols.join("|") + result.voicings.map((v) => v.join(",")).join("|");

  if (!result.events.length) {
    return (
      <div className="chord-roll is-empty">
        <p>{t("No bass notes to work with yet.")}</p>
      </div>
    );
  }

  return (
    <div className="chord-roll" role="img" aria-label={`${t("Chords")}: ${result.names.map(([, n]) => n).join(", ")}`}>
      <div className="chord-roll-names" aria-hidden="true">
        {labels.map(({ time, name, width }) => (
          <span
            key={`${time}-${name}`}
            className={`chord-roll-name ${width < 0.09 ? "is-tight" : ""}`}
            style={{ left: `${(time / total) * 100}%`, maxWidth: `${width * 100}%` }}
          >
            {name}
          </span>
        ))}
      </div>
      <div className="chord-roll-grid">
        <svg viewBox={`0 0 ${total} ${rows}`} preserveAspectRatio="none" aria-hidden="true">
          {Array.from({ length: bars * result.timing.tsnum + 1 }, (_, i) => {
            const x = i * result.timing.beat;
            const bar = i % result.timing.tsnum === 0;
            return <line key={i} x1={x} x2={x} y1={0} y2={rows} className={bar ? "roll-bar" : "roll-beat"} vectorEffect="non-scaling-stroke" />;
          })}
          {Array.from({ length: Math.ceil(rows / 12) + 1 }, (_, i) => {
            const c = Math.ceil(low / 12) * 12 + i * 12;
            return c > low && c < high ? (
              <line key={`c${c}`} x1={0} x2={total} y1={y(c) + 1} y2={y(c) + 1} className="roll-octave" vectorEffect="non-scaling-stroke" />
            ) : null;
          })}
          <g className="roll-bass">
            {result.bass.map(([pitch, time, length], i) => (
              <rect key={i} x={time} y={y(pitch) + 0.08} width={Math.max(1, length - 2)} height={0.84} />
            ))}
          </g>
          <g className="roll-chords" key={signature}>
            {result.events.map((e, i) => (
              <rect
                key={i}
                x={e.time}
                y={y(e.pitch) + 0.1}
                width={Math.max(1, e.length - 2)}
                height={0.8}
                style={{ opacity: 0.45 + 0.55 * e.velocity, animationDelay: `${Math.min(600, (e.time / total) * 700 + (e.pitch % 12) * 6)}ms` }}
              />
            ))}
          </g>
        </svg>
        {progress >= 0 && <div className="chord-roll-head" style={{ left: `${Math.min(100, progress * 100)}%` }} />}
      </div>
    </div>
  );
}
