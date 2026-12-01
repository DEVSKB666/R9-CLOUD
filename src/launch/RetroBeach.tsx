/**
 * Retro synthwave beach at sunset, drawn live on a canvas: gradient sky with
 * twinkling stars, a striped setting sun, purple mountains, a sea that reflects
 * the sun with shimmering bands and neon wave lines, a foamy shoreline on the
 * sand, and swaying palm silhouettes. Colours match the R9CLOUD logo
 * (yellow → orange → magenta, cyan accents). `tint` washes the scene with the
 * current member's colour; `still` renders a single frame (calm mode).
 */
import { useEffect, useRef } from "react";

const SKY = ["#0d0426", "#2a0b52", "#6b1475", "#c8216f", "#ff5a5f", "#ffb347"];

export function RetroBeach({ tint, still = false }: { tint?: string; still?: boolean }) {
  const canvas = useRef<HTMLCanvasElement>(null);

  useEffect(() => {
    const el = canvas.current;
    const ctx = el?.getContext("2d");
    if (!el || !ctx) return;
    // Rendered at 0.75× device pixels and scaled up by CSS: the scene is soft
    // gradients and glows, so this costs nothing visible and saves fill rate.
    const dpr = Math.min(window.devicePixelRatio || 1, 2) * 0.75;
    let w = 0;
    let h = 0;
    // Static layers (sky, sun glow, mountains, sea, sand) drawn once per resize.
    const base = document.createElement("canvas");
    const bctx = base.getContext("2d")!;
    const resize = () => {
      w = el.width = base.width = Math.round(el.clientWidth * dpr);
      h = el.height = base.height = Math.round(el.clientHeight * dpr);
      paintBase();
    };
    const paintBase = () => {
      const horizon = h * 0.6;
      const shore = h * 0.86;
      const sky = bctx.createLinearGradient(0, 0, 0, horizon);
      SKY.forEach((c, i) => sky.addColorStop(i / (SKY.length - 1), c));
      bctx.fillStyle = sky;
      bctx.fillRect(0, 0, w, horizon);
      const r = Math.min(w, h) * 0.24;
      const glow = bctx.createRadialGradient(w / 2, horizon - r * 0.38, r * 0.6, w / 2, horizon - r * 0.38, r * 2.6);
      glow.addColorStop(0, "rgba(255,120,90,0.55)");
      glow.addColorStop(1, "rgba(255,60,120,0)");
      bctx.fillStyle = glow;
      bctx.fillRect(0, 0, w, horizon);
      const sea = bctx.createLinearGradient(0, horizon, 0, shore);
      sea.addColorStop(0, "#3a0f63");
      sea.addColorStop(0.5, "#1c0a40");
      sea.addColorStop(1, "#0c0628");
      bctx.fillStyle = sea;
      bctx.fillRect(0, horizon, w, shore - horizon);
      const sand = bctx.createLinearGradient(0, shore, 0, h);
      sand.addColorStop(0, "#5a2350");
      sand.addColorStop(1, "#1a0a22");
      bctx.fillStyle = sand;
      bctx.fillRect(0, shore, w, h - shore);
    };
    resize();
    window.addEventListener("resize", resize);
    const stars = Array.from({ length: 140 }, () => ({ x: Math.random(), y: Math.random() * 0.42, r: Math.random() * 1.3 + 0.3, p: Math.random() * 6.28 }));
    let frame = 0;
    const start = performance.now();

    const draw = (now: number) => {
      const t = (now - start) / 1000;
      const horizon = h * 0.6;
      ctx.drawImage(base, 0, 0);
      // Stars.
      for (const s of stars) {
        ctx.globalAlpha = 0.35 + 0.65 * Math.abs(Math.sin(t * 1.3 + s.p));
        ctx.fillStyle = "#fff";
        ctx.beginPath();
        ctx.arc(s.x * w, s.y * h, s.r * dpr, 0, 6.28);
        ctx.fill();
      }
      ctx.globalAlpha = 1;
      // Sun glow + striped sun sitting on the horizon.
      const r = Math.min(w, h) * 0.24;
      const cx = w / 2;
      const cy = horizon - r * 0.38;
      ctx.save();
      ctx.beginPath();
      ctx.arc(cx, cy, r, 0, Math.PI * 2);
      ctx.clip();
      const sun = ctx.createLinearGradient(0, cy - r, 0, cy + r);
      sun.addColorStop(0, "#ffe66d");
      sun.addColorStop(0.45, "#ff9a3c");
      sun.addColorStop(1, "#ff2e88");
      ctx.fillStyle = sun;
      // Bands get thinner gaps toward the top and drift downward.
      const drift = (t * 14 * dpr) % (r * 0.16);
      let y = cy - r;
      ctx.fillRect(cx - r, y, r * 2, r * 1.05);
      for (let k = 0; k < 9; k++) {
        const gapY = cy - r * 0.05 + k * r * 0.16 + drift;
        const gap = r * (0.015 + k * 0.012);
        if (gapY > cy + r) break;
        y = gapY + gap;
        ctx.fillRect(cx - r, y, r * 2, r * 0.16 - gap);
      }
      ctx.restore();
      // Mountains.
      ctx.fillStyle = "#2b0d4d";
      ctx.beginPath();
      ctx.moveTo(0, horizon);
      const peaks = [0, 0.06, 0.12, 0.2, 0.28, 0.33, 0.67, 0.72, 0.8, 0.88, 0.94, 1];
      const heights = [0.02, 0.07, 0.035, 0.09, 0.04, 0.015, 0.015, 0.05, 0.1, 0.04, 0.075, 0.03];
      peaks.forEach((p, i) => ctx.lineTo(p * w, horizon - heights[i] * h));
      ctx.lineTo(w, horizon);
      ctx.fill();
      ctx.strokeStyle = "rgba(255,90,200,0.55)";
      ctx.lineWidth = 1.2 * dpr;
      ctx.stroke();
      // Sea.
      const shore = h * 0.86;
      // Sun reflection: shimmering horizontal bands under the sun.
      for (let i = 0; i < 26; i++) {
        const p = i / 26;
        const yy = horizon + 4 * dpr + p * (shore - horizon) * 0.9;
        const width = r * (1.5 - p * 0.9) * (0.75 + 0.25 * Math.sin(t * 2.2 + i * 1.7));
        ctx.globalAlpha = (1 - p) * 0.55;
        ctx.fillStyle = i % 3 === 0 ? "#ffd36e" : "#ff5a8a";
        ctx.fillRect(cx - width / 2 + Math.sin(t * 1.4 + i) * 6 * dpr, yy, width, Math.max(1, (1.2 + p * 3) * dpr));
      }
      ctx.globalAlpha = 1;
      // Neon wave lines rolling toward the shore (perspective spacing).
      for (let i = 0; i < 12; i++) {
        const phase = ((t * 0.18 + i / 12) % 1);
        const yy = horizon + (shore - horizon) * phase ** 1.8;
        ctx.globalAlpha = 0.15 + phase * 0.45;
        ctx.strokeStyle = i % 2 ? "#3dd8ff" : "#ff4fd8";
        ctx.lineWidth = (0.6 + phase * 1.8) * dpr;
        ctx.beginPath();
        for (let x = 0; x <= w; x += 24 * dpr) {
          const wy = yy + Math.sin(x / (90 * dpr) + t * 1.6 + i) * (1 + phase * 5) * dpr;
          if (x === 0) ctx.moveTo(x, wy);
          else ctx.lineTo(x, wy);
        }
        ctx.stroke();
      }
      ctx.globalAlpha = 1;
      // Foam: a wavy line washing in and out.
      const wash = Math.sin(t * 0.9) * 8 * dpr;
      ctx.strokeStyle = "rgba(220,250,255,0.75)";
      ctx.lineWidth = 2.2 * dpr;
      ctx.beginPath();
      for (let x = 0; x <= w; x += 16 * dpr) {
        const fy = shore + wash + Math.sin(x / (55 * dpr) + t * 2) * 3 * dpr;
        if (x === 0) ctx.moveTo(x, fy);
        else ctx.lineTo(x, fy);
      }
      ctx.stroke();
      if (!still) frame = requestAnimationFrame(draw);
    };
    frame = requestAnimationFrame(draw);
    return () => {
      cancelAnimationFrame(frame);
      window.removeEventListener("resize", resize);
    };
  }, [still]);

  return (
    <div className="retro-beach" aria-hidden="true">
      <canvas ref={canvas} />
      {/* Member colour wash: a plain overlay with a CSS colour transition. */}
      <div className="beach-tint" style={{ backgroundColor: tint ?? "transparent" }} />
      <Palm className="palm palm-left" />
      <Palm className="palm palm-right" />
    </div>
  );
}

/** Palm tree silhouette (original artwork). */
function Palm({ className }: { className: string }) {
  return (
    <svg className={className} viewBox="0 0 220 420" preserveAspectRatio="xMidYMax meet">
      <g fill="#120419">
        <path d="M112 420 C108 330 104 250 118 170 C122 150 128 132 132 118 L140 120 C134 140 128 160 126 180 C116 255 122 330 128 420 Z" />
        <g className="palm-fronds">
          <path d="M136 118 C100 90 60 92 18 118 C60 100 98 104 134 124 Z" />
          <path d="M136 118 C118 70 84 44 40 40 C84 58 112 84 132 122 Z" />
          <path d="M136 118 C150 70 178 46 214 44 C180 64 158 90 140 122 Z" />
          <path d="M138 120 C176 104 206 112 220 140 C196 124 170 120 140 126 Z" />
          <path d="M136 120 C116 132 96 160 92 196 C104 164 120 142 140 126 Z" />
          <path d="M138 120 C160 136 176 162 180 196 C168 166 154 146 136 128 Z" />
          <circle cx="132" cy="124" r="7" />
          <circle cx="142" cy="128" r="6" />
        </g>
      </g>
    </svg>
  );
}
