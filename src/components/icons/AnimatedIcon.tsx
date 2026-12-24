/**
 * Icons that move once when the button around them is pointed at or pressed.
 *
 * Shapes and motion adapted from lucide-animated (https://lucide-animated.com),
 * MIT License, Copyright (c) 2024-2026 pqoqubbw. Shapes from Lucide, ISC License.
 */
import { useEffect, useRef, type ReactNode } from "react";
import { motion, useAnimationControls, type Variants } from "motion/react";
import { useEffects } from "../../motion/EffectsProvider";

/** Every movement ends where it began, so an icon can be replayed at any time. */
const move = (animate: Record<string, number[]>, duration = 0.6, delay = 0): Variants => ({
  normal: Object.fromEntries(Object.entries(animate).map(([key, values]) => [key, values[values.length - 1]])),
  play: { ...animate, transition: { duration, delay, ease: "easeInOut" } },
});
const draw = (delay = 0) => move({ pathLength: [0, 1], opacity: [0, 1] }, 0.45, delay);
const bar = (low: number, delay: number) => move({ scaleY: [1, low, 1.12, 1] }, 0.75, delay);
const twinkle = (delay: number) => move({ opacity: [1, 0, 1], scale: [1, 0.4, 1] }, 0.6, delay);
const keyPress = (delay: number) => move({ scaleY: [1, 1.5, 1] }, 0.3, delay);

const ICONS = {
  sounds: (
    <>
      <path d="M2 10v3" />
      <motion.path d="M6 6v11" variants={bar(0.35, 0)} />
      <motion.path d="M10 3v18" variants={bar(0.4, 0.08)} />
      <motion.path d="M14 8v7" variants={bar(1.5, 0.04)} />
      <motion.path d="M18 5v13" variants={bar(0.5, 0.12)} />
      <path d="M22 10v3" />
    </>
  ),
  heart: (
    <motion.path
      d="M19 14c1.49-1.46 3-3.21 3-5.5A5.5 5.5 0 0 0 16.5 3c-1.76 0-3 .5-4.5 2-1.5-1.5-2.74-2-4.5-2A5.5 5.5 0 0 0 2 8.5c0 2.3 1.5 4.05 3 5.5l7 7Z"
      variants={move({ scale: [1, 1.16, 0.96, 1.1, 1] }, 0.75)}
    />
  ),
  sliders: (
    <>
      <path d="M3 4h18M3 12h18M3 20h18" opacity={0.45} />
      <motion.path d="M14 2v4" variants={move({ x: [0, -6, 0] }, 0.8)} />
      <motion.path d="M8 10v4" variants={move({ x: [0, 7, 0] }, 0.8, 0.05)} />
      <motion.path d="M16 18v4" variants={move({ x: [0, -8, 0] }, 0.8, 0.1)} />
    </>
  ),
  note: (
    <motion.g variants={move({ rotate: [0, -12, 9, -5, 0], y: [0, -2, 0, -1, 0] }, 0.75)}>
      <circle cx="8" cy="18" r="4" />
      <path d="M12 18V2l7 4" />
    </motion.g>
  ),
  box: (
    <>
      <motion.path
        d="M21 8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16Z"
        variants={draw()}
      />
      <motion.path d="m3.3 7 8.7 5 8.7-5" variants={draw(0.12)} />
      <motion.path d="M12 22V12" variants={draw(0.2)} />
    </>
  ),
  folder: (
    <motion.path
      d="m6 14 1.5-2.9A2 2 0 0 1 9.24 10H20a2 2 0 0 1 1.94 2.5l-1.54 6a2 2 0 0 1-1.95 1.5H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9l.81 1.2a2 2 0 0 0 1.67.9H18a2 2 0 0 1 2 2v2"
      variants={move({ rotate: [0, -8, 6, -4, 0] })}
    />
  ),
  sparkles: (
    <>
      <motion.path
        d="M9.937 15.5A2 2 0 0 0 8.5 14.063l-6.135-1.582a.5.5 0 0 1 0-.962L8.5 9.936A2 2 0 0 0 9.937 8.5l1.582-6.135a.5.5 0 0 1 .963 0L14.063 8.5A2 2 0 0 0 15.5 9.937l6.135 1.581a.5.5 0 0 1 0 .964L15.5 14.063a2 2 0 0 0-1.437 1.437l-1.582 6.135a.5.5 0 0 1-.963 0z"
        variants={move({ scale: [1, 0.86, 1.06, 1] }, 0.7)}
      />
      <motion.path d="M20 3v4M22 5h-4" variants={twinkle(0.1)} />
      <motion.path d="M4 17v2M5 18H3" variants={twinkle(0.25)} />
    </>
  ),
  layers: (
    <>
      <path d="m12.83 2.18a2 2 0 0 0-1.66 0L2.6 6.08a1 1 0 0 0 0 1.83l8.58 3.91a2 2 0 0 0 1.66 0l8.58-3.9a1 1 0 0 0 0-1.83Z" />
      <motion.path d="m22 12.65-9.17 4.16a2 2 0 0 1-1.66 0L2 12.65" variants={move({ y: [0, -5, 0] }, 0.7)} />
      <motion.path d="m22 17.65-9.17 4.16a2 2 0 0 1-1.66 0L2 17.65" variants={move({ y: [0, -9, 0] }, 0.7)} />
    </>
  ),
  keys: (
    <>
      <rect width="20" height="16" x="2" y="4" rx="2" />
      <path d="M6 8h4M14 8h.01M18 8h.01M2 12h20" />
      {[6, 10, 14, 18].map((x, i) => (
        <motion.path key={x} d={`M${x} 12v4`} style={{ originY: 0 }} variants={keyPress(i * 0.1)} />
      ))}
    </>
  ),
  wand: (
    <>
      <motion.g variants={move({ rotate: [0, -14, 10, 0] }, 0.65)}>
        <path d="m21.64 3.64-1.28-1.28a1.21 1.21 0 0 0-1.72 0L2.36 18.64a1.21 1.21 0 0 0 0 1.72l1.28 1.28a1.2 1.2 0 0 0 1.72 0L21.64 5.36a1.2 1.2 0 0 0 0-1.72" />
        <path d="m14 7 3 3" />
      </motion.g>
      <motion.path d="M5 6v4M7 8H3" variants={twinkle(0.2)} />
      <motion.path d="M19 14v4M21 16h-4" variants={twinkle(0.3)} />
      <motion.path d="M10 2v2M11 3H9" variants={twinkle(0.4)} />
    </>
  ),
  download: (
    <>
      <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4" />
      <motion.path d="m7 10 5 5 5-5M12 15V3" variants={move({ y: [0, -3, 2.5, 0] }, 0.65)} />
    </>
  ),
  settings: (
    <motion.g variants={move({ rotate: [0, 180] }, 0.8)}>
      <path d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z" />
      <circle cx="12" cy="12" r="3" />
    </motion.g>
  ),
  bell: (
    <motion.g style={{ originY: 0 }} variants={move({ rotate: [0, -14, 12, -8, 5, 0] }, 0.75)}>
      <path d="M6 8a6 6 0 0 1 12 0c0 7 3 9 3 9H3s3-2 3-9" />
      <path d="M10.3 21a1.94 1.94 0 0 0 3.4 0" />
    </motion.g>
  ),
  refresh: (
    <motion.g variants={move({ rotate: [0, 180] })}>
      <path d="M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8" />
      <path d="M21 3v5h-5" />
      <path d="M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16" />
      <path d="M8 16H3v5" />
    </motion.g>
  ),
  shield: (
    <>
      <path d="M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z" />
      <motion.path d="m9 12 2 2 4-4" variants={draw()} />
    </>
  ),
  signOut: (
    <>
      <path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4" />
      <motion.path d="m16 17 5-5-5-5M21 12H9" variants={move({ x: [0, 3, -1, 0] }, 0.5)} />
    </>
  ),
} satisfies Record<string, ReactNode>;

export type AnimatedIconName = keyof typeof ICONS;

export function AnimatedIcon({ name, size = 19 }: { name: AnimatedIconName; size?: number }) {
  const ref = useRef<SVGSVGElement>(null);
  const controls = useAnimationControls();
  const { iconMotion } = useEffects();
  useEffect(() => {
    const target = ref.current?.closest("button, a, [role=menuitem]");
    if (!iconMotion || !target) return;
    const play = () => {
      controls.set("normal");
      void controls.start("play");
    };
    target.addEventListener("pointerenter", play);
    target.addEventListener("click", play);
    return () => {
      target.removeEventListener("pointerenter", play);
      target.removeEventListener("click", play);
    };
  }, [controls, iconMotion]);
  return (
    <motion.svg
      ref={ref}
      className="animated-icon"
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={2}
      strokeLinecap="round"
      strokeLinejoin="round"
      initial={false}
      animate={controls}
      aria-hidden
    >
      {ICONS[name]}
    </motion.svg>
  );
}
