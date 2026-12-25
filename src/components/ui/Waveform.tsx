import { t } from "../../lib/i18n";
import { memo, useEffect, useId, useMemo, useRef, useState } from "react";
import { call, time } from "../../lib/api";
import { WaveCanvas } from "./WaveCanvas";
import type { WaveformLevelV4 } from "../../hooks/waveforms";

const COVER_RETRY_EVENT = "r9-covers-retry";
/** Covers that loaded (data URLs), newest last. Failures are never kept. */
const coverCache = new Map<string, string>();
const coverRequests = new Map<string, Promise<string>>();
const COVER_CACHE_SIZE = 300;
/** At most this many covers load at once (a pack list mounts many). */
const COVER_PARALLEL = 6;
let coverRunning = 0;
const coverQueue: (() => void)[] = [];
/** Wait before each new try after a cover failed: grows, then stays at a minute. */
export const COVER_RETRY_MS = [1500, 3000, 6000, 12_000, 24_000, 48_000, 60_000];

export function fetchCover(id: string): Promise<string> {
  const cached = coverCache.get(id);
  if (cached) return Promise.resolve(cached);
  let request = coverRequests.get(id);
  if (request) return request;
  request = new Promise<string>((resolve, reject) => {
    const run = () => {
      coverRunning++;
      call<string>("cover_preview", { id })
        .then((url) => {
          if (typeof url !== "string" || !url.startsWith("data:image/")) throw new Error("Not an image");
          coverCache.delete(id);
          coverCache.set(id, url);
          if (coverCache.size > COVER_CACHE_SIZE) coverCache.delete(coverCache.keys().next().value!);
          resolve(url);
        })
        .catch(reject)
        .finally(() => {
          coverRunning--;
          coverRequests.delete(id);
          coverQueue.shift()?.();
        });
    };
    if (coverRunning < COVER_PARALLEL) run();
    else coverQueue.push(run);
  });
  coverRequests.set(id, request);
  return request;
}

/** For tests: forget every loaded cover. */
export function resetCoversForTests() {
  coverCache.clear();
  coverRequests.clear();
  coverQueue.length = 0;
  coverRunning = 0;
}
/** Ask every pack cover that failed (e.g. before sign-in) to load again. */
export function retryCovers() {
  window.dispatchEvent(new Event(COVER_RETRY_EVENT));
}

interface Props {
  values: number[];
  envelope?: string;
  lanes?: number;
  progress?: number;
  coverage?: number;
  active?: boolean;
  large?: boolean;
  duration?: number;
  onSeek?: (fraction: number) => void;
  /** Called continuously while dragging (rAF-throttled) for realtime scrubbing. */
  onScrub?: (fraction: number) => void;
  /** High-resolution v4 data; when present it is drawn on a HiDPI canvas. */
  level?: WaveformLevelV4 | null;
}

function clamp(value: number) {
  return Number.isFinite(value) ? Math.max(0, Math.min(1, value)) : 0;
}

function envelopeValues(encoded: string, lanes: number) {
  const maximum = 1024 * lanes * 2;
  if (encoded.length > Math.ceil(maximum / 3) * 4) return [];
  try {
    const bytes = atob(encoded);
    if (bytes.length % (lanes * 2) || bytes.length > maximum) return [];
    return Array.from(bytes, (byte) => {
      const unsigned = byte.charCodeAt(0);
      const signed = unsigned > 127 ? unsigned - 256 : unsigned;
      return Math.sign(signed) * Math.min(1, (signed / 127) ** 2);
    });
  } catch {
    return [];
  }
}

function peakPaths(data: string | number[], channels: number, lanes: number, width: number, large: boolean) {
  const extrema = typeof data === "string"
    ? envelopeValues(data, channels)
    : data.flatMap(peak => [-clamp(peak), clamp(peak)]);
  const bins = extrema.length / (channels * 2);
  if (!bins || !width) return [];

  const columns = Math.min(bins, Math.max(1, Math.floor(width / (large ? 1 : 2))));
  const laneHeight = 100 / lanes;
  return Array.from({ length: lanes }, (_, lane) => {
    const center = (lane + 0.5) * laneHeight;
    const amplitude = laneHeight * (large ? 0.42 : 0.46);
    const upper: string[] = [];
    const lower: string[] = [];
    for (let column = 0; column < columns; column++) {
      const first = Math.floor(column * bins / columns);
      const end = Math.floor((column + 1) * bins / columns);
      let low = 1;
      let high = -1;
      for (let bin = first; bin < end; bin++) {
        const start = (bin * channels + (lanes > 1 ? lane : 0)) * 2;
        const count = lanes > 1 ? 1 : channels;
        for (let channel = 0; channel < count; channel++) {
          low = Math.min(low, extrema[start + channel * 2]);
          high = Math.max(high, extrema[start + channel * 2 + 1]);
        }
      }
      // A column covers exactly the time interval of the bins it aggregates.
      const left = (width * first / bins).toFixed(2);
      const right = (width * end / bins).toFixed(2);
      upper.push(`${left} ${(center - amplitude * high).toFixed(2)}H${right}`);
      lower.push(`${right} ${(center - amplitude * low).toFixed(2)}H${left}`);
    }
    return `M${upper.join("L")}L${lower.reverse().join("L")}Z`;
  });
}

function timelineTicks(duration: number, width: number) {
  if (!Number.isFinite(duration) || duration <= 0) return [];
  const interval = duration / Math.max(2, Math.floor(width / 58));
  const magnitude = 10 ** Math.floor(Math.log10(interval));
  const step = magnitude * ([1, 2, 5, 10].find(n => n * magnitude >= interval) ?? 10);
  if (!(step > 0)) return [];
  return Array.from({ length: Math.max(0, Math.ceil(duration / step) - 1) },
    (_, index) => width * (index + 1) * step / duration);
}

function cursorTime(seconds: number) {
  const milliseconds = Math.round(seconds * 1000);
  return `${time(milliseconds / 1000)}.${String(milliseconds % 1000).padStart(3, "0")}`;
}

let lastRowWidth = 0;
export const Waveform = memo(function Waveform({
  values,
  envelope,
  lanes = 1,
  progress = 0,
  coverage = 1,
  active = false,
  large = false,
  duration = 0,
  onSeek,
  onScrub,
  level,
}: Props) {
  const [drag, setDrag] = useState<number | null>(null);
  const [hover, setHover] = useState<number | null>(null);
  // Rows of one list are equally wide: start from the last one instead of drawing twice.
  const [paintWidth, setPaintWidth] = useState(() => (large ? 0 : lastRowWidth));
  const surface = useRef<HTMLDivElement>(null);
  const pointer = useRef<number | null>(null);
  const scrubFrame = useRef<number | null>(null);
  const scrubTarget = useRef<number | null>(null);
  const scrub = (position: number) => {
    if (!onScrub) return;
    scrubTarget.current = position;
    if (scrubFrame.current !== null) return;
    scrubFrame.current = requestAnimationFrame(() => {
      scrubFrame.current = null;
      if (scrubTarget.current !== null) onScrub(scrubTarget.current);
    });
  };
  const id = useId();
  const clip = `${id}-progress`;
  const shape = `${id}-shape`;
  const width = paintWidth || (large ? 480 : 120);
  const played = clamp(progress);
  const cursor = drag ?? hover;
  const marker = drag ?? played;

  useEffect(() => {
    if (!surface.current || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(([entry]) => {
      const width = Math.round(entry.contentRect.width);
      if (width <= 0) return;
      if (!large) lastRowWidth = width;
      setPaintWidth(width);
    });
    observer.observe(surface.current);
    return () => observer.disconnect();
  }, [large]);

  const data = envelope ?? values;
  const channels = envelope && Number.isInteger(lanes) && lanes >= 1 && lanes <= 8 ? lanes : 1;
  const displayed = large ? Math.min(2, channels) : 1;
  const shownWidth = width * clamp(coverage);
  const paths = useMemo(() => peakPaths(data, channels, displayed, shownWidth, large),
    [data, channels, displayed, shownWidth, large]);
  const ticks = useMemo(() => large ? timelineTicks(duration, width) : [], [duration, width, large]);
  const fraction = (element: HTMLDivElement, x: number) => {
    const bounds = element.getBoundingClientRect();
    return clamp((x - bounds.left) / bounds.width);
  };
  const clearDrag = () => {
    if (scrubFrame.current !== null) cancelAnimationFrame(scrubFrame.current);
    scrubFrame.current = null;
    scrubTarget.current = null;
    pointer.current = null;
    setDrag(null);
    setHover(null);
  };

  return (
    <div
      ref={surface}
      className={`waveform${active ? " active" : ""}${large ? " large" : ""}${level ? " has-canvas" : ""}`}
      role={onSeek ? "slider" : undefined}
      aria-label={onSeek ? t("Playback position") : undefined}
      aria-valuemin={onSeek ? 0 : undefined}
      aria-valuemax={onSeek ? 100 : undefined}
      aria-valuenow={onSeek ? Math.round(marker * 100) : undefined}
      aria-valuetext={onSeek && duration > 0 ? `${(marker * duration).toFixed(2)} ${t("seconds")}` : undefined}
      tabIndex={onSeek ? 0 : undefined}
      onKeyDown={(event) => {
        if (!onSeek) return;
        const next = {
          ArrowRight: marker + 0.02, ArrowUp: marker + 0.02,
          ArrowLeft: marker - 0.02, ArrowDown: marker - 0.02,
          Home: 0, End: 1,
        }[event.key];
        if (next !== undefined) {
          event.preventDefault();
          onSeek(clamp(next));
        }
      }}
      onPointerDown={(event) => {
        if (!onSeek || event.button !== 0 || pointer.current !== null) return;
        pointer.current = event.pointerId;
        event.currentTarget.focus({ preventScroll: true });
        event.currentTarget.setPointerCapture?.(event.pointerId);
        const position = fraction(event.currentTarget, event.clientX);
        setDrag(position);
        scrub(position);
      }}
      onPointerMove={(event) => {
        if (!onSeek) return;
        const position = fraction(event.currentTarget, event.clientX);
        if (pointer.current === event.pointerId) {
          setDrag(position);
          scrub(position);
        }
        else if (pointer.current === null && event.pointerType === "mouse") setHover(position);
      }}
      onPointerLeave={() => setHover(null)}
      onPointerUp={(event) => {
        if (pointer.current !== event.pointerId) return;
        clearDrag();
        onSeek?.(fraction(event.currentTarget, event.clientX));
      }}
      onPointerCancel={(event) => {
        if (pointer.current === event.pointerId) clearDrag();
      }}
      onLostPointerCapture={(event) => {
        if (pointer.current === event.pointerId) clearDrag();
      }}
      onClick={(event) => event.stopPropagation()}
    >
      {level && <WaveCanvas level={level} lanes={large ? 2 : 1} progress={drag ?? played} />}
      <svg viewBox={`0 0 ${width} 100`} preserveAspectRatio="none" aria-hidden="true">
        <defs>
          <g id={shape}>
            {paths.map((path, lane) => <path key={lane} className="waveform-lane" d={path} />)}
          </g>
          <linearGradient id={`${id}-fill`} x1="0%" x2="0%" y1="0%" y2="100%">
            <stop className="waveform-fill-edge" offset="0%" />
            <stop className="waveform-fill-core" offset="48%" />
            <stop className="waveform-fill-edge" offset="100%" />
          </linearGradient>
          <clipPath id={clip}><rect width={width * played} height={100} /></clipPath>
        </defs>
        <path className="waveform-grid" vectorEffect="non-scaling-stroke" d={
          ticks.map(x => `M${x.toFixed(2)} 0V100`).join("") +
          (displayed === 2 ? `M0 50H${width}` : "")
        } />
        <path className="waveform-zero" vectorEffect="non-scaling-stroke"
          d={displayed === 2 ? `M0 25H${width}M0 75H${width}` : `M0 50H${width}`} />
        <use href={`#${shape}`} fill={`url(#${id}-fill)`} />
        {played > 0 &&
          <use className="waveform-played" href={`#${shape}`} clipPath={`url(#${clip})`} />}
        {onSeek && (active || played > 0) &&
          <path className="waveform-playhead" vectorEffect="non-scaling-stroke"
            d={`M${width * played} 0V100`} />}
        {onSeek && cursor !== null &&
          <path className="waveform-cursor" vectorEffect="non-scaling-stroke"
            d={`M${width * cursor} 0V100`} />}
      </svg>
      {onSeek && cursor !== null && duration > 0 &&
        <span className="waveform-cursor-time" aria-hidden="true"
          style={{ left: `clamp(31px, ${cursor * 100}%, calc(100% - 31px))` }}>
          {cursorTime(cursor * duration)}
        </span>}
    </div>
  );
});
/** Two letters for a pack without artwork: "DVRKCLOUD Melodic Bass" → "DM". */
export function monogram(name: string): string {
  const words = name
    .replace(/[^\p{L}\p{N}\s]/gu, " ")
    .split(/\s+/)
    .filter((w) => w && !/^(vol|the|of|and|sample|samples|pack|by)$/i.test(w));
  return (words.length > 1 ? words[0][0] + words[1][0] : (words[0] ?? "").slice(0, 2)).toUpperCase();
}

export function PackArt({
  color = "mint",
  name = "",
  small = false,
  coverAssetId,
}: {
  color?: string;
  name?: string;
  small?: boolean;
  coverAssetId?: string | null;
}) {
  const [cover, setCover] = useState<{ id: string; url: string } | null>(() =>
    coverAssetId && coverCache.has(coverAssetId) ? { id: coverAssetId, url: coverCache.get(coverAssetId)! } : null,
  );
  const [broken, setBroken] = useState(0);
  useEffect(() => {
    if (!coverAssetId) return;
    let active = true;
    let retry: number | undefined;
    let loaded = false;
    let tries = 0;
    const id = coverAssetId;
    const load = () => {
      window.clearTimeout(retry);
      fetchCover(id).then(
        (url) => {
          if (!active) return;
          loaded = true;
          setCover({ id, url });
        },
        () => {
          if (!active) return;
          // Not there yet (signed out, not made on the server yet, network):
          // keep trying while the cover is on screen, less and less often.
          retry = window.setTimeout(load, COVER_RETRY_MS[Math.min(tries++, COVER_RETRY_MS.length - 1)]);
        },
      );
    };
    load();
    // Sign-in, a sync, the network or the window coming back: try now.
    const again = () => {
      if (loaded || !active) return;
      tries = 0;
      load();
    };
    window.addEventListener(COVER_RETRY_EVENT, again);
    window.addEventListener("online", again);
    window.addEventListener("focus", again);
    return () => {
      active = false;
      window.clearTimeout(retry);
      window.removeEventListener(COVER_RETRY_EVENT, again);
      window.removeEventListener("online", again);
      window.removeEventListener("focus", again);
    };
  }, [coverAssetId, broken]);
  if (cover && cover.id === coverAssetId)
    return <div className={`pack-art cover-art ${small ? "small" : ""}`} aria-hidden="true"><img
          src={cover.url}
          alt=""
          loading="lazy"
          onError={() => {
            // A bad image: forget it and load it again.
            coverCache.delete(cover.id);
            setCover(null);
            setBroken((n) => n + 1);
          }}
        /></div>;
  return (
    <div
      className={`pack-art ${color} ${small ? "small" : ""}`}
      aria-hidden="true"
    >
      <div className="art-orbit" />
      <div className="art-lines" />
      {small && name && <span className="art-monogram">{monogram(name)}</span>}
      {!small && (
        <>
          <span className="art-label">{t("R9-CLOUD COLLECTION")}</span>
          <strong>{name}</strong>
          <span className="art-number">{t("R9 / SOUND SERIES")}</span>
        </>
      )}
    </div>
  );
}
