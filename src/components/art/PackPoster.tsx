import { memo } from "react";

// The cover of a pack that has none: a small retro sunset over the sea. The figure
// follows from the pack's name, so a pack always gets the same evening.

const n = (v: number) => String(Math.round(v * 10) / 10);

function random(text: string) {
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) h = Math.imul(h ^ text.charCodeAt(i), 0x01000193);
  return () => {
    h = (h + 0x6d2b79f5) | 0;
    let v = Math.imul(h ^ (h >>> 15), 1 | h);
    v = (v + Math.imul(v ^ (v >>> 7), 61 | v)) ^ v;
    return ((v ^ (v >>> 14)) >>> 0) / 4294967296;
  };
}

/** A sun cut by ever wider slits towards the horizon. */
function sun(cx: number, cy: number, r: number) {
  const half = (y: number) => Math.sqrt(Math.max(0, r * r - (y - cy) ** 2));
  const slab = (a: number, b: number) => `M${n(cx - half(a))} ${n(a)}H${n(cx + half(a))}A${r} ${r} 0 0 1 ${n(cx + half(b))} ${n(b)}H${n(cx - half(b))}A${r} ${r} 0 0 1 ${n(cx - half(a))} ${n(a)}Z`;
  const top = cy - r * 0.05;
  let d = `M${n(cx - half(top))} ${n(top)}A${r} ${r} 0 0 1 ${n(cx + half(top))} ${n(top)}Z`;
  for (let y = top, i = 0; y < cy + r - 2; i++) {
    const gap = 1 + i * 0.55;
    const band = Math.max(1, r * 0.2 - i * 0.7);
    d += slab(y + gap, Math.min(cy + r - 0.1, y + gap + band));
    y += gap + band;
  }
  return d;
}

const LAND = [
  // Islands, a headland, a sail, and birds.
  (h: number) => `M0 ${h}Q12 ${h - 7} 22 ${h - 4}T40 ${h}ZM66 ${h}Q80 ${h - 11} 100 ${h - 8}V${h}Z`,
  (h: number) => `M0 ${h}V${h - 15}Q14 ${h - 19} 24 ${h - 9}T46 ${h}Z`,
  (h: number) => `M22 ${h + 5}H38L35 ${h + 9}H25ZM29.5 ${h + 3.5}V${h - 13}L21.5 ${h + 3.5}ZM31 ${h + 3.5}V${h - 10}L37.5 ${h + 3.5}Z`,
  (h: number) => `M16 ${h - 39}q3-3 5 0q2-3 5 0q-3-1.4-5 1.4q-2-2.8-5-1.4ZM30 ${h - 46}q2.4-2.4 4 0q1.6-2.4 4 0q-2.4-1-4 1.2q-1.6-2.2-4-1.2Z`,
];

const cache = new Map<string, { sun: string; sea: string; light: string; land: string }>();
export function packPoster(name: string) {
  let poster = cache.get(name);
  if (!poster) {
    const next = random(name || "R9");
    const horizon = 62 + Math.round(next() * 8);
    const r = 20 + Math.round(next() * 7);
    const cx = 34 + Math.round(next() * 34);
    let light = "";
    for (let y = horizon + 2.5, i = 0; y < 98; i++) {
      const w = (r * 0.95 - i * 1.5) * (0.55 + next() * 0.6);
      if (w > 1.5) light += `M${n(cx - w + (next() - 0.5) * 6)} ${n(y)}h${n(w * 2)}v${n(1 + i * 0.12)}h${n(-w * 2)}Z`;
      y += 3 + i * 0.35;
    }
    poster = { sun: sun(cx, horizon - r * 0.55, r), sea: `M0 ${horizon}H100V100H0Z`, light, land: LAND[Math.floor(next() * LAND.length)](horizon) };
    if (cache.size > 400) cache.delete(cache.keys().next().value!);
    cache.set(name, poster);
  }
  return poster;
}

export const PackPoster = memo(function PackPoster({ name }: { name: string }) {
  const { sun, sea, light, land } = packPoster(name);
  return (
    <svg viewBox="0 0 100 100" className="pack-poster" preserveAspectRatio="xMidYMid slice" aria-hidden="true">
      <path className="poster-sun" d={sun} />
      <path className="poster-sea" d={sea} />
      <path className="poster-light" d={light} />
      <path className="poster-land" d={land} />
    </svg>
  );
});
