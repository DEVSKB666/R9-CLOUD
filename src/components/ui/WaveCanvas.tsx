import { useEffect, useRef } from "react";
import type { WaveformLevelV4 } from "../../hooks/waveforms";

/** Low/mid/high colours (Night Session violet / amber / teal). */
const BAND_RGB: [number, number, number][] = [
  [139, 123, 255],
  [255, 178, 63],
  [124, 240, 214],
];

function bandColor(bands: [number, number, number] | undefined, alpha: number) {
  if (!bands) return `rgba(255,178,63,${alpha})`;
  const total = bands[0] + bands[1] + bands[2] || 1;
  const mix = [0, 1, 2].map((c) =>
    Math.round(BAND_RGB.reduce((sum, rgb, b) => sum + rgb[c] * (bands[b] / total), 0)),
  );
  return `rgba(${mix[0]},${mix[1]},${mix[2]},${alpha})`;
}

/**
 * Paint one layer (all lanes) at device resolution: a light peak envelope with a
 * solid RMS body coloured by frequency content.
 */
export function paintWaveform(
  ctx: CanvasRenderingContext2D,
  level: WaveformLevelV4,
  width: number,
  height: number,
  lanes: number,
  dim: boolean,
) {
  ctx.clearRect(0, 0, width, height);
  const channels = level.min.length;
  const shown = Math.max(1, Math.min(lanes, channels));
  const laneHeight = height / shown;
  const columns = Math.max(1, Math.floor(width));
  for (let lane = 0; lane < shown; lane++) {
    const center = (lane + 0.5) * laneHeight;
    const amplitude = laneHeight * 0.46;
    const source = shown === 1 ? Array.from({ length: channels }, (_, c) => c) : [lane];
    for (let x = 0; x < columns; x++) {
      const first = Math.floor((x * level.bins) / columns);
      const end = Math.max(first + 1, Math.floor(((x + 1) * level.bins) / columns));
      let low = 0;
      let high = 0;
      let rms = 0;
      let band: [number, number, number] = [0, 0, 0];
      for (let bin = first; bin < end && bin < level.bins; bin++) {
        for (const c of source) {
          low = Math.min(low, level.min[c][bin] / 127);
          high = Math.max(high, level.max[c][bin] / 127);
          rms = Math.max(rms, level.rms[c][bin] / 255);
        }
        const b = level.bands[bin];
        if (b) band = [band[0] + b[0], band[1] + b[1], band[2] + b[2]];
      }
      // Gentle perceptual lift so quiet tails stay visible without clipping peaks.
      const lift = (v: number) => Math.sign(v) * Math.sqrt(Math.abs(v));
      const top = center - amplitude * lift(high);
      const bottom = center - amplitude * lift(low);
      ctx.fillStyle = bandColor(band, dim ? 0.22 : 0.45);
      ctx.fillRect(x, top, 1, Math.max(1, bottom - top));
      const body = amplitude * lift(rms);
      ctx.fillStyle = bandColor(band, dim ? 0.5 : 1);
      ctx.fillRect(x, center - body, 1, Math.max(1, body * 2));
    }
  }
}

/** HiDPI canvas waveform; played part bright, the rest dimmed. */
export function WaveCanvas({
  level,
  lanes = 2,
  progress,
}: {
  level: WaveformLevelV4;
  lanes?: number;
  progress: number;
}) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const layers = useRef<{ key: string; dim: HTMLCanvasElement; bright: HTMLCanvasElement } | null>(null);
  const size = useRef({ w: 0, h: 0 });

  // Repaint the cached layers when data or size changes; compose on every progress tick.
  useEffect(() => {
    const element = canvas.current;
    if (!element || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(([entry]) => {
      const dpr = window.devicePixelRatio || 1;
      size.current = {
        w: Math.round(entry.contentRect.width * dpr),
        h: Math.round(entry.contentRect.height * dpr),
      };
      layers.current = null;
      compose();
    });
    observer.observe(element);
    return () => observer.disconnect();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [level, lanes]);

  const compose = () => {
    const element = canvas.current;
    const { w, h } = size.current;
    if (!element || !w || !h) return;
    const ctx = element.getContext("2d");
    if (!ctx) return;
    if (element.width !== w || element.height !== h) {
      element.width = w;
      element.height = h;
    }
    const key = `${w}x${h}:${level.bins}:${lanes}`;
    if (!layers.current || layers.current.key !== key) {
      const make = (dim: boolean) => {
        const layer = document.createElement("canvas");
        layer.width = w;
        layer.height = h;
        const c = layer.getContext("2d");
        if (c) paintWaveform(c, level, w, h, lanes, dim);
        return layer;
      };
      layers.current = { key, dim: make(true), bright: make(false) };
    }
    const played = Math.max(0, Math.min(1, progress)) * w;
    ctx.clearRect(0, 0, w, h);
    ctx.drawImage(layers.current.dim, 0, 0);
    if (played > 0) ctx.drawImage(layers.current.bright, 0, 0, played, h, 0, 0, played, h);
  };

  useEffect(compose);

  return <canvas ref={canvas} className="waveform-canvas" aria-hidden="true" />;
}
