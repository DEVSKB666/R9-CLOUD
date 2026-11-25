import { useEffect, useRef } from "react";
import { useEffects } from "../../motion/EffectsProvider";

/**
 * R9 signature visual: a radial "sound sculpture" built from a sound's waveform
 * (energy per segment drives each spoke) in the page's palette. It breathes slowly
 * at rest and pulses with the music while a preview plays. Respects effect levels.
 */
export function SoundSculpture({
  levels,
  palette,
  playing,
  seed,
}: {
  levels: number[];
  palette: string[];
  playing: boolean;
  seed: string;
}) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const { level, visible } = useEffects();
  const live = useRef({ playing, levels, palette });
  live.current = { playing, levels, palette };

  useEffect(() => {
    const element = canvas.current;
    const ctx = element?.getContext("2d");
    if (!element || !ctx) return;
    let raf = 0;
    let energy = 0;
    const hash = Array.from(seed).reduce((h, c) => (h * 31 + c.charCodeAt(0)) >>> 0, 7);
    const draw = (time: number) => {
      const dpr = window.devicePixelRatio || 1;
      const w = element.clientWidth * dpr;
      const h = element.clientHeight * dpr;
      if (element.width !== w || element.height !== h) {
        element.width = w;
        element.height = h;
      }
      const { playing: on, levels: data, palette: colors } = live.current;
      energy += ((on ? 1 : 0.25) - energy) * 0.04;
      ctx.clearRect(0, 0, w, h);
      const cx = w / 2;
      const cy = h / 2;
      const radius = Math.min(w, h) * 0.22;
      const spokes = 180;
      const t = time / 1000;
      const motion = level === "full" ? 1 : 0;
      for (let ring = 0; ring < 3; ring++) {
        const color = colors[ring % Math.max(1, colors.length)] ?? "#FFB23F";
        ctx.strokeStyle = color;
        ctx.globalAlpha = 0.85 - ring * 0.22;
        ctx.lineWidth = Math.max(1, (2.2 - ring * 0.5) * dpr);
        ctx.lineCap = "round";
        ctx.beginPath();
        for (let i = 0; i < spokes; i++) {
          const a = (i / spokes) * Math.PI * 2 + ring * 0.35 + motion * t * (0.05 + ring * 0.02) * (hash % 2 ? 1 : -1);
          const v = data.length ? data[Math.floor((i / spokes) * data.length) % data.length] : 0.4;
          const wobble = motion * Math.sin(t * (1.4 + ring * 0.5) + i * 0.21 + hash) * 0.08;
          const length = radius * (0.18 + v * (0.55 + energy * 0.65) + wobble) * (1 - ring * 0.18);
          const inner = radius * (0.92 + ring * 0.16);
          ctx.moveTo(cx + Math.cos(a) * inner, cy + Math.sin(a) * inner);
          ctx.lineTo(cx + Math.cos(a) * (inner + length), cy + Math.sin(a) * (inner + length));
        }
        ctx.stroke();
      }
      const glow = ctx.createRadialGradient(cx, cy, 0, cx, cy, radius * 0.9);
      glow.addColorStop(0, `${colors[0] ?? "#FFB23F"}55`);
      glow.addColorStop(1, "transparent");
      ctx.globalAlpha = 0.6 + energy * 0.4;
      ctx.fillStyle = glow;
      ctx.beginPath();
      ctx.arc(cx, cy, radius * 0.9, 0, Math.PI * 2);
      ctx.fill();
      ctx.globalAlpha = 1;
      if (level === "full" && visible) raf = requestAnimationFrame(draw);
    };
    raf = requestAnimationFrame(draw);
    return () => cancelAnimationFrame(raf);
  }, [level, visible, seed]);

  return <canvas ref={canvas} className="sound-sculpture" aria-hidden="true" />;
}
