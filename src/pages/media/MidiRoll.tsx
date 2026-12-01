import { useEffect, useMemo, useRef, useState } from "react";
import { ZoomIn, ZoomOut } from "lucide-react";
import { t } from "../../lib/i18n";
import { IconButton } from "../../components/ui/Primitives";
import { midiTimeline, type MidiNote, type MidiPreview } from "./midiTimeline";

const keyboardWidth = 47;
const rulerHeight = 36;
const rollHeight = 344;
const blackKeys = new Set([1, 3, 6, 8, 10]);
const bpmLabel = (bpm: number) => new Intl.NumberFormat(undefined, { maximumFractionDigits: 2 }).format(bpm);

export function MidiRoll({ a, b, label, reference }: { a: MidiPreview; b?: MidiPreview; label: string; reference?: string }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const [zoom, setZoom] = useState(8);
  const [bar, setBar] = useState(0);
  const [track, setTrack] = useState(-1);
  const [width, setWidth] = useState(640);
  const [theme, setTheme] = useState(() => document.documentElement.dataset.theme);
  const timeline = useMemo(() => midiTimeline(a, b), [a, b]);
  const notes = useMemo(() => track < 0 ? a.notes : a.notes.filter(note => note.track === track), [a.notes, track]);
  const visibleBars = Math.min(timeline.bars, zoom);
  const offset = Math.min(bar, timeline.bars - visibleBars);
  const first = timeline.bar(offset);
  const end = timeline.bar(offset + visibleBars - 1).end;
  const tempo = timeline.tempoAt(first.start);
  const bpm = tempo ? `${bpmLabel(tempo.bpm)} BPM` : t("120 BPM · MIDI default");
  const tempoChanges = useMemo(() => timeline.tempo.filter(event => event.beat > first.start && event.beat < end),
    [timeline, first.start, end]);
  const meter = `${first.numerator}/${first.denominator}`;

  useEffect(() => {
    const element = canvas.current;
    if (!element) return;
    const resize = new ResizeObserver(([entry]) => setWidth(Math.max(1, Math.round(entry.contentRect.width))));
    resize.observe(element);
    const observer = new MutationObserver(() => setTheme(document.documentElement.dataset.theme));
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
    return () => { resize.disconnect(); observer.disconnect(); };
  }, []);

  useEffect(() => {
    const element = canvas.current;
    const ctx = element?.getContext("2d");
    if (!element || !ctx || width <= keyboardWidth) return;
    const ratio = Math.min(window.devicePixelRatio || 1, 2);
    element.width = Math.round(width * ratio);
    element.height = Math.round(rollHeight * ratio);
    ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
    const style = getComputedStyle(element);
    const color = (token: string) => style.getPropertyValue(token).trim();
    const paint = (token: string, x: number, y: number, w: number, h: number) => {
      ctx.fillStyle = color(token);
      ctx.fillRect(x, y, w, h);
    };
    const scale = (width - keyboardWidth) / (end - first.start);
    const xAt = (beat: number) => keyboardWidth + (beat - first.start) * scale;

    let low = 127;
    let high = 0;
    for (const series of [notes, b?.notes ?? []]) {
      for (const note of series) {
        low = Math.min(low, note.pitch);
        high = Math.max(high, note.pitch);
      }
    }
    if (low > high) { low = 55; high = 72; }
    const padding = Math.max(1, Math.ceil((13 - (high - low)) / 2));
    low = Math.max(0, low - padding);
    high = Math.min(127, high + padding);
    const unit = (rollHeight - rulerHeight) / (high - low + 1);
    const yAt = (pitch: number) => rulerHeight + (high - pitch) * unit;

    paint("--media-grid", 0, 0, width, rollHeight);
    paint("--media-ruler", 0, 0, width, rulerHeight);
    ctx.font = "11px ui-monospace, monospace";
    ctx.textBaseline = "middle";
    for (let pitch = low; pitch <= high; pitch++) {
      const y = yAt(pitch);
      const black = blackKeys.has(pitch % 12);
      if (black) paint("--media-row-dark", keyboardWidth, y, width - keyboardWidth, unit);
      paint(black ? "--media-key-black" : "--media-key-white", 0, y, keyboardWidth, unit);
      paint("--media-row-line", 0, y, width, 1 / ratio);
      if (pitch % 12 === 0) {
        paint("--media-grid-major", keyboardWidth, y + unit, width - keyboardWidth, 1 / ratio);
      }
    }
    ctx.fillStyle = color("--text");
    for (let pitch = Math.ceil(low / 12) * 12; pitch <= high; pitch += 12) {
      ctx.fillText(`C${Math.floor(pitch / 12)}`, 9, yAt(pitch) + unit / 2);
    }

    for (let number = offset; number < offset + visibleBars; number++) {
      const segment = timeline.bar(number);
      const x = xAt(segment.start);
      const beatPixels = segment.beat * scale;
      for (let beat = segment.start; beat < segment.end; beat += segment.beat) {
        if (beat > segment.start && beatPixels >= 9)
          paint("--media-grid-beat", Math.floor(xAt(beat)), 23, 1 / ratio, rollHeight - 23);
        if (beatPixels >= 36) {
          for (let division = 1; division < 4; division++) {
            const time = beat + segment.beat * division / 4;
            if (time < segment.end)
              paint("--media-row-line", Math.floor(xAt(time)), rulerHeight, 1 / ratio, rollHeight - rulerHeight);
          }
        }
      }
      paint("--media-grid-major", Math.floor(x), 0, 1, rollHeight);
      if ((segment.end - segment.start) * scale >= 18) {
        ctx.fillStyle = color("--text");
        ctx.fillText(String(number + 1), x + 6, 12);
      }
      if (number > offset && segment.firstBar === number && (segment.end - segment.start) * scale >= 58) {
        ctx.fillStyle = color("--media-contrast");
        ctx.fillText(`${segment.numerator}/${segment.denominator}`, x + 28, 12);
      }
    }
    paint("--media-grid-major", 0, rulerHeight - 1, width, 1);
    paint("--media-grid-major", keyboardWidth - 1, rulerHeight, 1, rollHeight - rulerHeight);

    function draw(midi: MidiPreview, items: MidiNote[], comparison: boolean) {
      if (!ctx) return;
      ctx.fillStyle = color("--accent");
      ctx.strokeStyle = color("--media-contrast");
      ctx.setLineDash(comparison ? [3, 2] : []);
      for (const note of items) {
        const from = note.start / midi.ticksPerBeat;
        const to = (note.start + note.length) / midi.ticksPerBeat;
        if (to <= first.start || from >= end) continue;
        const x = xAt(Math.max(from, first.start));
        const w = Math.min(width - x, Math.max(1, xAt(Math.min(to, end)) - x));
        const y = yAt(note.pitch) + 1;
        const h = Math.max(1, unit - 2);
        if (comparison) ctx.strokeRect(x + 0.5, y + 0.5, Math.max(0, w - 1), Math.max(0, h - 1));
        else {
          ctx.beginPath();
          ctx.roundRect(x, y, w, h, Math.min(2, w / 2, h / 2));
          ctx.fill();
        }
      }
      ctx.setLineDash([]);
    }
    draw(a, notes, false);
    if (b) draw(b, b.notes, true);

    let previousLabel = keyboardWidth - 70;
    for (const change of tempoChanges) {
      const x = xAt(change.beat);
      paint("--media-contrast", x, 22, 2, 12);
      const label = bpmLabel(change.bpm);
      if (x - previousLabel >= 54 && x + ctx.measureText(label).width + 7 < width) {
        ctx.fillStyle = color("--media-contrast");
        ctx.fillText(label, x + 5, 28);
        previousLabel = x;
      }
    }
  }, [width, theme, a, b, notes, timeline, offset, visibleBars, first.start, end, tempoChanges]);

  return <div className="media-roll-panel">
    <div className="media-roll-controls">
      <div className="media-roll-facts">
        <span className="media-roll-tempo" title={t("Tempo at the first visible bar")}>{bpm}</span>
        <span aria-label={`${t("Time signature")} ${meter}`}>{meter}</span>
        <span>{timeline.bars} {t("bars")}</span>
      </div>
      <div className="media-roll-tools">
        <label><span>{t("Track")}</span>
          <select value={track} onChange={event => setTrack(Number(event.target.value))}>
            <option value={-1}>{t("All tracks")}</option>
            {a.tracks.map((name, index) => <option key={index} value={index}>{name}</option>)}
          </select>
        </label>
        <div className="media-roll-zoom">
          <IconButton label="Zoom out" disabled={visibleBars >= Math.min(timeline.bars, 32)}
            onClick={() => setZoom(Math.min(32, visibleBars * 2))}><ZoomOut size={16} /></IconButton>
          <IconButton label="Zoom in" disabled={visibleBars <= 1}
            onClick={() => setZoom(Math.max(1, Math.ceil(visibleBars / 2)))}><ZoomIn size={16} /></IconButton>
        </div>
      </div>
    </div>
    <canvas ref={canvas} role="img" aria-label={`${label} · ${notes.length} ${t("notes")} · ${bpm} · ${meter}${reference ? ` / B ${reference}` : ""}`} />
    <div className="media-roll-position">
      <span>{t("Bar")} {offset + 1}–{offset + visibleBars}</span>
      {timeline.bars > visibleBars &&
        <input type="range" aria-label={t("First visible bar")} min={0} max={timeline.bars - visibleBars}
          value={offset} onChange={event => setBar(Number(event.target.value))} />}
    </div>
    {a.truncated && <p className="muted-text">{t("This MIDI preview shows the first notes that could be read.")}</p>}
  </div>;
}

