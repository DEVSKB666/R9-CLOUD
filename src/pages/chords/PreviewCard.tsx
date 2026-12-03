import { useCallback, useEffect, useMemo, useState } from "react";
import { ChevronLeft, Eye, Play, Shuffle, Square } from "lucide-react";
import { t } from "../../lib/i18n";
import { keyName, Options, run, type OptionInput } from "../../lib/chords/engine";
import { ChordRoll } from "./ChordRoll";
import { ChordPreview } from "./preview";
import { EXAMPLES, PPQ } from "./examples";

/** What the current style makes of an example bass, to see and hear before
 *  pressing the key in FL Studio (where the chords follow your own bass). */
export function PreviewCard({ options, setOptions }: { options: OptionInput; setOptions: (patch: Partial<OptionInput>) => void }) {
  const [exampleId, setExampleId] = useState(EXAMPLES[0].id);
  const example = EXAMPLES.find((e) => e.id === exampleId) ?? EXAMPLES[0];
  const result = useMemo(() => run(example.notes, PPQ, 4, 4, new Options(options)), [example, options]);
  const player = useMemo(() => new ChordPreview(), []);
  const [progress, setProgress] = useState(-1);
  const variation = options.variation ?? 0;

  const seconds = useMemo(() => {
    const ticks = Math.max(result.timing.bar, ...result.bass.map(([, s, l]) => s + l), ...result.events.map((e) => e.time + e.length));
    const bars = Math.ceil(ticks / result.timing.bar - 1e-6);
    return (bars * result.timing.bar * 60) / example.bpm / result.ppq;
  }, [result, example.bpm]);

  const stop = useCallback(() => {
    player.stop();
    setProgress(-1);
  }, [player]);

  const play = () => {
    if (player.playing) return stop();
    player.onEnd = () => setProgress(-1);
    player.play(result, example.bpm, true);
    const tick = () => {
      const position = player.position();
      if (position < 0) return;
      setProgress(Math.max(0, position / seconds));
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  };

  // A change while listening: play the new chords so what you hear is what you see.
  useEffect(() => {
    if (player.playing) player.play(result, example.bpm, true);
  }, [result, example.bpm, player]);
  useEffect(() => () => player.dispose(), [player]);

  const playing = progress >= 0;
  return (
    <section className="chords-card chords-preview" aria-labelledby="chords-preview-title">
      <header className="chords-card-head">
        <Eye size={16} aria-hidden="true" />
        <h2 id="chords-preview-title">{t("Chord preview")}</h2>
        <dl className="chords-facts">
          <div>
            <dt>{t("Key")}</dt>
            <dd>{keyName(result.key) || "–"}</dd>
          </div>
          <div>
            <dt>{t("Tempo")}</dt>
            <dd>{example.bpm} BPM</dd>
          </div>
        </dl>
      </header>

      <div className="chords-row">
        <span className="chords-label" id="chords-example-label">
          {t("Example bass")}
        </span>
        <div className="chords-chips" role="radiogroup" aria-labelledby="chords-example-label">
          {EXAMPLES.map((e) => (
            <button key={e.id} role="radio" aria-checked={e.id === example.id} className="chords-chip" onClick={() => setExampleId(e.id)}>
              {t(e.name)}
            </button>
          ))}
        </div>
      </div>

      <ChordRoll result={result} progress={progress} />

      <div className="chords-transport">
        <button className="chords-play" onClick={play} aria-label={playing ? t("Stop") : t("Play")} disabled={!result.events.length}>
          {playing ? <Square size={18} fill="currentColor" /> : <Play size={20} fill="currentColor" />}
        </button>
        <span className="chords-play-label">{t("In FL Studio the chords follow your own bass.")}</span>
        <div className="chords-variation">
          <button className="icon-button" onClick={() => setOptions({ variation: Math.max(0, variation - 1) })} disabled={variation === 0} aria-label={t("Previous idea")}>
            <ChevronLeft size={17} />
          </button>
          <span>{variation === 0 ? t("Best fit") : `${t("Idea")} ${variation + 1}`}</span>
          <button className="button secondary" onClick={() => setOptions({ variation: Math.min(9, variation + 1) })} disabled={variation === 9}>
            <Shuffle size={15} />
            {t("Try another idea")}
          </button>
        </div>
      </div>
    </section>
  );
}
