import { lazy, memo, Suspense, useEffect, useMemo, useState, type CSSProperties, type ReactNode } from "react";
import { usePlaying } from "../hooks/playback";
import { useEffects } from "../motion/EffectsProvider";
import { playAmbience } from "./ambience";
import { useScene, type SceneId } from "./scenes";
import batStrip from "./art/bat.webp";
import bareTree from "./art/bare-tree.webp";
import boat from "./art/boat.webp";
import burstGold from "./art/burst-gold.webp";
import burstRose from "./art/burst-rose.webp";
import burstSea from "./art/burst-sea.webp";
import krathong from "./art/krathong.webp";
import palmA from "./art/palm-a.webp";
import redLantern from "./art/red-lantern.webp";
import reindeer from "./art/reindeer.webp";
import skyLantern from "./art/sky-lantern.webp";
import sleigh from "./art/sleigh.webp";
import "./scenes.css";

const Sea = lazy(() => import("../components/reactbits/Sea"));

/* ---------- Falling and rising things -------------------------------------- */

/** One 480px tile of small shapes; a layer is this tile repeated and slid by its height. */
function tile(count: number, seed: number, draw: (x: number, y: number, k: number, turn: number) => string) {
  let h = seed;
  const next = () => ((h = (h * 16807) % 2147483647) - 1) / 2147483646;
  let body = "";
  for (let i = 0; i < count; i++) body += draw(14 + next() * 452, 14 + next() * 452, next(), next() * 360);
  return `url("data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="480" height="480">${body}</svg>`)}")`;
}
const r1 = (v: number) => v.toFixed(1);
const dot = (fill: string, min: number, max: number) => (x: number, y: number, k: number) =>
  `<circle cx="${r1(x)}" cy="${r1(y)}" r="${r1(min + k * (max - min))}" fill="${fill}" opacity="${r1(0.45 + k * 0.5)}"/>`;
const shape = (d: string, fills: string[], size: number) => (x: number, y: number, k: number, turn: number) =>
  `<path transform="translate(${r1(x)} ${r1(y)}) rotate(${r1(turn)}) scale(${r1(size * (0.6 + k * 0.7))})" fill="${fills[Math.floor(k * 97) % fills.length]}" opacity="${r1(0.6 + k * 0.35)}" d="${d}"/>`;
const HEART = "M0 7C-9 0-7-7-3.4-7-1.4-7 0-5 0-4 0-5 1.4-7 3.4-7 7-7 9 0 0 7Z";
const PETAL = "M0-6C5-4 5 3 0 6-5 3-5-4 0-6Z";
const FLOWER = [0, 72, 144, 216, 288].map((a) => { const t = (a * Math.PI) / 180; const p = (r: number, o: number) => `${(r * Math.cos(t + o)).toFixed(1)} ${(r * Math.sin(t + o)).toFixed(1)}`; return `M0 0Q${p(6, -0.75)} ${p(9, 0)}Q${p(6, 0.6)} 0 0Z`; }).join("");
const DROP = "M0-7C3-2 4 0 4 2.4A4 4 0 0 1-4 2.4C-4 0-3-2 0-7Z";

interface Drift { image: string; seconds: number; sway: number; up?: boolean; front?: boolean; opacity?: number }
const DRIFT: Partial<Record<SceneId, () => Drift[]>> = {
  christmas: () => [
    { image: tile(46, 11, dot("#dfeaff", 0.8, 1.8)), seconds: 24, sway: 26, opacity: 0.7 },
    { image: tile(22, 29, dot("#ffffff", 1.6, 3)), seconds: 15, sway: 40 },
    { image: tile(8, 71, dot("#ffffff", 1.6, 3.2)), seconds: 9.5, sway: 70, front: true, opacity: 0.5 },
  ],
  newyear: () => [{ image: tile(26, 17, shape("M-3-1.4H3V1.4H-3Z", ["#ffd76a", "#ff6f91", "#6fd8ff", "#c9a2ff"], 1.1)), seconds: 17, sway: 44, opacity: 0.8 }],
  chinese: () => [
    { image: tile(16, 23, shape(PETAL, ["#ffb3bd", "#ff7d8e", "#ffd9dd"], 0.9)), seconds: 19, sway: 60 },
    { image: tile(26, 31, dot("#ffd36b", 0.8, 1.8)), seconds: 23, sway: 30, up: true, opacity: 0.8 },
  ],
  valentine: () => [
    { image: tile(13, 37, shape(HEART, ["#ff7fa3", "#ffb3c7", "#ff5c86"], 1)), seconds: 21, sway: 40, up: true, opacity: 0.8 },
    { image: tile(4, 41, shape(HEART, ["#ffd2de"], 1.7)), seconds: 13, sway: 56, up: true, front: true, opacity: 0.4 },
  ],
  songkran: () => [
    { image: tile(14, 43, shape(FLOWER, ["#fff6df", "#ffe7a8", "#ffd0da"], 0.9)), seconds: 20, sway: 64 },
    { image: tile(20, 47, (x, y, k) => shape(DROP, ["#bff0ff", "#8fdcff"], 0.7)(x, y, k, 0)), seconds: 6.5, sway: 0, opacity: 0.55 },
  ],
  halloween: () => [{ image: tile(24, 59, dot("#ffa24d", 0.8, 2)), seconds: 16, sway: 40, up: true, opacity: 0.85 }],
  loykrathong: () => [{ image: tile(24, 61, dot("#ffe08a", 0.7, 1.7)), seconds: 26, sway: 36, up: true, opacity: 0.8 }],
};

function DriftLayers({ scene, front, calm }: { scene: SceneId; front: boolean; calm: boolean }) {
  const layers = useMemo(() => DRIFT[scene]?.() ?? [], [scene]);
  // Calm effects keep one layer, behind the app.
  const shown = calm ? (front ? [] : layers.filter((l) => !l.front).slice(0, 1)) : layers.filter((l) => !!l.front === front);
  return shown.map((l, i) => (
    <i
      key={`${scene}${i}`}
      className={`drift ${l.up ? "is-up" : ""}`}
      style={{ backgroundImage: l.image, animationDuration: `${l.seconds}s`, opacity: l.opacity ?? 1, "--sway": `${l.sway}px` } as CSSProperties}
    />
  ));
}

/* ---------- What each scene holds ------------------------------------------ */

/** A herd in full gallop pulling the sleigh. Each animal is a strip of eight frames. */
function Herd() {
  return (
    <div className="herd">
      <img className="herd-sleigh" src={sleigh} alt="" />
      {[0, 1, 2, 3].map((i) => (
        <div key={i} className="deer" style={{ "--d": `${-0.17 * i}s`, "--lift": `${(i % 2) * 5}px` } as CSSProperties}>
          <img src={reindeer} alt="" />
          {i === 3 && <b />}
        </div>
      ))}
    </div>
  );
}

const many = (count: number, make: (i: number) => ReactNode) => Array.from({ length: count }, (_, i) => make(i));
const at = (style: Record<string, string>) => style as CSSProperties;

function Lanterns() {
  return many(9, (i) => (
    <img key={i} className="sky-lantern" src={skyLantern} alt="" style={at({ left: `${(i * 37 + 9) % 96}%`, "--size": `${22 + ((i * 7) % 4) * 12}px`, "--t": `${26 + ((i * 5) % 7) * 4}s`, "--d": `${-((i * 11) % 40)}s` })} />
  ));
}
function Fireworks() {
  const art = [burstGold, burstRose, burstSea];
  return many(6, (i) => (
    <img key={i} className="burst" src={art[i % 3]} alt="" style={at({ left: `${[62, 78, 90, 48, 70, 30][i]}%`, top: `${[40, 130, 30, 70, 210, 40][i]}px`, "--size": `${[300, 220, 260, 200, 180, 240][i]}px`, "--d": `${[0, 1.7, 3.1, 4.4, 5.3, 2.3][i]}s` })} />
  ));
}

const SCENE: Record<SceneId, { sea?: [string, string, string]; art: ReactNode }> = {
  sunset: {
    sea: ["#f58a5e", "#4a1c5c", "#ffc886"],
    art: <><i className="land is-island" /><img className="boat" src={boat} alt="" /><img className="palm is-a" src={palmA} alt="" /></>,
  },
  christmas: { art: <><i className="aurora" /><i className="land is-pines-far" /><Herd /><i className="land is-pines-near" /></> },
  newyear: { sea: ["#33366f", "#0d1030", "#ffcf7c"], art: <><Fireworks /><i className="land is-skyline" /></> },
  chinese: {
    art: <><i className="land is-hills" />{many(7, (i) => <img key={i} className="hung" src={redLantern} alt="" style={at({ left: `${[20, 33, 47, 60, 73, 85, 94][i]}%`, "--size": `${[56, 84, 62, 96, 70, 104, 64][i]}px`, "--drop": `${[-10, 26, 4, 60, -4, 44, 90][i]}px`, "--d": `${-i * 0.9}s` })} />)}</>,
  },
  valentine: { sea: ["#ff9fb2", "#6d2352", "#ffd9e2"], art: <><i className="land is-island" /><img className="boat" src={boat} alt="" /></> },
  songkran: { sea: ["#ffc489", "#1d5876", "#fff0c4"], art: <><i className="land is-temples" /><img className="palm is-a" src={palmA} alt="" /></> },
  halloween: {
    art: <><i className="land is-hills" /><img className="bare-tree" src={bareTree} alt="" />
      {many(7, (i) => <div key={i} className="bat" style={at({ top: `${[90, 150, 60, 210, 120, 250, 180][i]}px`, "--size": `${[64, 44, 36, 54, 30, 40, 72][i]}px`, "--t": `${[17, 23, 29, 20, 33, 26, 15][i]}s`, "--d": `${-i * 4.3}s` })}><div><img src={batStrip} alt="" /></div></div>)}
      <i className="fog" /><i className="fog is-two" /></>,
  },
  loykrathong: {
    sea: ["#4b4a8c", "#0f1538", "#ffd894"],
    art: <><i className="land is-temples" /><Lanterns />{many(4, (i) => <img key={i} className="krathong" src={krathong} alt="" style={at({ "--size": `${[92, 64, 118, 76][i]}px`, top: `calc(var(--horizon) + ${[22, 8, 330, 44][i]}px)`, "--t": `${[80, 110, 64, 95][i]}s`, "--d": `${[-52, -70, -30, -12][i]}s` })} />)}</>,
  },
};

/** Whether decoration may move: the window is in front (a DAW is not). */
function useHere() {
  const [here, setHere] = useState(() => document.hasFocus());
  useEffect(() => {
    const look = () => setHere(document.hasFocus() && document.visibilityState !== "hidden");
    window.addEventListener("focus", look);
    window.addEventListener("blur", look);
    document.addEventListener("visibilitychange", look);
    return () => {
      window.removeEventListener("focus", look);
      window.removeEventListener("blur", look);
      document.removeEventListener("visibilitychange", look);
    };
  }, []);
  useEffect(() => void document.documentElement.toggleAttribute("data-away", !here), [here]);
  return here;
}

function Ambience({ here }: { here: boolean }) {
  const { scene, sound, volume } = useScene();
  const playing = usePlaying();
  const on = sound && here && !playing;
  useEffect(() => {
    playAmbience(on ? scene : null, volume);
    if (!on) return;
    // The system may hold audio back until the first click or key.
    const wake = () => playAmbience(scene, volume);
    const once = { once: true } as const;
    window.addEventListener("pointerdown", wake, once);
    window.addEventListener("keydown", wake, once);
    return () => {
      window.removeEventListener("pointerdown", wake);
      window.removeEventListener("keydown", wake);
    };
  }, [on, scene, volume]);
  useEffect(() => () => playAmbience(null, 0), []);
  return null;
}

/** The scene behind the whole window, and the few things that pass in front of it. */
export const SceneStage = memo(function SceneStage() {
  const { level } = useEffects();
  const { scene } = useScene();
  const here = useHere();
  const { sea, art } = SCENE[scene];
  return (
    <>
      <Ambience here={here} />
      <div className="scene" key={scene} aria-hidden="true">
        <i className="scene-stars" />
        <i className="scene-orb" />
        <i className="scene-clouds" />
        <div className="scene-ground">
          {sea && <i className="scene-glitter" />}
          {sea && level === "full" && (
            <Suspense fallback={null}><Sea horizon={sea[0]} wave={sea[1]} crest={sea[2]} sunX={0.76} paused={!here} /></Suspense>
          )}
        </div>
        {art}
        {level !== "off" && <DriftLayers scene={scene} front={false} calm={level !== "full"} />}
      </div>
      {level === "full" && <div className="scene-front" key={`${scene}-front`} aria-hidden="true"><DriftLayers scene={scene} front calm={false} /></div>}
    </>
  );
});
