// The sound of a scene, made on the spot from noise and a few tones: no audio files.
// It is only ever a background: it fades out while a sample plays, and when another
// window (a DAW) is in front, and then the audio engine sleeps.
import type { SceneId } from "./scenes";

type Stop = () => void;
interface Desk { ctx: AudioContext; out: AudioNode; noise: AudioBuffer }

const between = (a: number, b: number) => a + Math.random() * (b - a);
const pick = <T,>(from: readonly T[]) => from[Math.floor(Math.random() * from.length)];

function noiseBuffer(ctx: AudioContext) {
  const seconds = 6;
  const buffer = ctx.createBuffer(2, ctx.sampleRate * seconds, ctx.sampleRate);
  for (let c = 0; c < 2; c++) {
    const data = buffer.getChannelData(c);
    let last = 0;
    for (let i = 0; i < data.length; i++) {
      last = (last + 0.04 * (Math.random() * 2 - 1)) / 1.04;
      data[i] = last * 6 + (Math.random() * 2 - 1) * 0.12;
    }
    // Join the end to the start, so the loop has no click.
    const join = Math.floor(ctx.sampleRate / 4);
    for (let i = 0; i < join; i++) data[data.length - join + i] *= 1 - i / join;
    for (let i = 0; i < join; i++) data[i] *= i / join;
  }
  return buffer;
}

/** Filtered noise that swells: surf, wind or a stream. */
function bed({ ctx, out, noise }: Desk, type: BiquadFilterType, freq: number, q: number, gain: number, period: number, depth: number, pan = 0): Stop {
  const filter = new BiquadFilterNode(ctx, { type, frequency: freq, Q: q });
  const level = new GainNode(ctx, { gain });
  const lfo = new OscillatorNode(ctx, { frequency: 1 / period });
  lfo.connect(new GainNode(ctx, { gain: gain * depth })).connect(level.gain);
  lfo.connect(new GainNode(ctx, { gain: freq * depth * 0.4 })).connect(filter.frequency);
  // Two copies half a loop apart: each covers the other's fade at the seam.
  const sources = [0, 3].map((offset) => {
    const source = new AudioBufferSourceNode(ctx, { buffer: noise, loop: true });
    source.connect(filter);
    source.start(0, offset);
    return source;
  });
  filter.connect(level).connect(new StereoPannerNode(ctx, { pan })).connect(out);
  lfo.start();
  return () => { sources.forEach((source) => source.stop()); lfo.stop(); };
}

/** One struck or plucked note; `partials` are [ratio, level] pairs. */
function note({ ctx, out }: Desk, freq: number, gain: number, decay: number, partials: number[][], at = 0, type: OscillatorType = "sine") {
  const start = ctx.currentTime + 0.02 + at;
  const pan = new StereoPannerNode(ctx, { pan: between(-0.7, 0.7) });
  pan.connect(out);
  for (const [ratio, level] of partials) {
    const osc = new OscillatorNode(ctx, { type, frequency: freq * ratio });
    const env = new GainNode(ctx, { gain: 0 });
    const length = decay / Math.sqrt(ratio);
    env.gain.setValueAtTime(0, start);
    env.gain.linearRampToValueAtTime(Math.max(0.0002, gain * level), start + 0.006);
    env.gain.exponentialRampToValueAtTime(0.0001, start + length);
    osc.connect(env).connect(pan);
    osc.start(start);
    osc.stop(start + length + 0.05);
  }
}

/** A short burst of noise: a crack, a boom or a drop of water. */
function hit({ ctx, out, noise }: Desk, type: BiquadFilterType, freq: number, gain: number, decay: number, at = 0) {
  const start = ctx.currentTime + 0.02 + at;
  const source = new AudioBufferSourceNode(ctx, { buffer: noise });
  const env = new GainNode(ctx, { gain: 0 });
  env.gain.setValueAtTime(gain, start);
  env.gain.exponentialRampToValueAtTime(0.0001, start + decay);
  source.connect(new BiquadFilterNode(ctx, { type, frequency: freq })).connect(env).connect(new StereoPannerNode(ctx, { pan: between(-0.8, 0.8) })).connect(out);
  source.start(start, between(0.5, 4), decay + 0.1);
}

function every({ ctx }: Desk, min: number, max: number, play: () => void): Stop {
  let timer = 0;
  const next = () => {
    timer = window.setTimeout(() => {
      if (ctx.state === "running") play();
      next();
    }, between(min, max) * 1000);
  };
  next();
  return () => clearTimeout(timer);
}

const BELL = [[1, 1], [2.76, 0.45], [5.4, 0.22]];
const STRING = [[1, 1], [2, 0.5], [3, 0.28], [4, 0.14], [5, 0.07]];
const WOOD = [[1, 1], [3.9, 0.22]];

const surf = (d: Desk, gain = 1) => [
  bed(d, "lowpass", 520, 0.4, 0.5 * gain, 9.5, 0.7, -0.35),
  bed(d, "lowpass", 900, 0.3, 0.26 * gain, 6.8, 0.85, 0.4),
  bed(d, "highpass", 2600, 0.3, 0.05 * gain, 9.5, 0.9, 0.1),
];

const PLAY: Record<SceneId, (d: Desk) => Stop[]> = {
  sunset: (d) => surf(d, 0.42),
  christmas: (d) => [
    bed(d, "bandpass", 420, 1.6, 0.42, 11, 0.8, -0.3),
    bed(d, "bandpass", 900, 3, 0.16, 7.3, 0.9, 0.4),
    // Sleigh bells pass by, and a music box plays a few notes.
    every(d, 7, 13, () => { for (let i = 0; i < 14; i++) note(d, between(3900, 4700), 0.02 * Math.sin((Math.PI * (i + 1)) / 15), 0.22, BELL, i * 0.21 + (i % 2) * 0.03); }),
    every(d, 3, 7, () => note(d, pick([523.25, 587.33, 659.25, 783.99, 880, 1046.5]), 0.035, 2.4, BELL)),
  ],
  newyear: (d) => [
    ...surf(d, 0.4),
    every(d, 1.6, 4.5, () => { hit(d, "lowpass", between(90, 150), 1.3, 1.5); for (let i = 0; i < 16; i++) hit(d, "highpass", 3200, 0.05, 0.05, 0.5 + Math.random() * 1.1); }),
  ],
  chinese: (d) => [
    bed(d, "lowpass", 300, 0.4, 0.16, 12, 0.6),
    every(d, 1.4, 3.6, () => { const f = pick([293.66, 329.63, 392, 440, 493.88, 587.33]); note(d, f, 0.07, 2.2, STRING, 0, "triangle"); if (Math.random() < 0.4) note(d, f * 1.5, 0.04, 1.8, STRING, 0.18, "triangle"); }),
    every(d, 12, 24, () => { for (let i = 0; i < 26; i++) hit(d, "bandpass", between(1500, 3000), 0.16, 0.05, i * 0.07 + Math.random() * 0.04); }),
  ],
  valentine: (d) => [
    ...surf(d, 0.55),
    every(d, 5, 8, () => pick([[261.63, 329.63, 392, 493.88], [220, 261.63, 329.63, 392], [174.61, 261.63, 329.63, 440]]).forEach((f, i) => note(d, f, 0.035, 5, [[1, 1], [2, 0.18]], i * 0.24))),
  ],
  songkran: (d) => [
    bed(d, "bandpass", 1400, 0.5, 0.2, 4.2, 0.5, -0.3),
    bed(d, "lowpass", 480, 0.4, 0.26, 7, 0.6, 0.3),
    every(d, 0.4, 1.6, () => note(d, between(700, 1900), 0.03, 0.12, [[1, 1], [1.6, 0.3]])),
    every(d, 2.2, 5, () => { const scale = [392, 440, 493.88, 587.33, 659.25]; for (let i = 0; i < 4; i++) note(d, pick(scale), 0.06, 0.5, WOOD, i * 0.2); }),
  ],
  halloween: (d) => [
    bed(d, "bandpass", 260, 4, 0.55, 13, 0.85, -0.4),
    bed(d, "bandpass", 560, 7, 0.26, 8.5, 0.95, 0.5),
    every(d, 9, 17, () => [0, 0.42, 0.72].forEach((at, i) => note(d, i ? 330 : 350, 0.05, 0.42, [[1, 1], [2, 0.1]], at))),
    every(d, 14, 26, () => note(d, 98, 0.13, 6, BELL)),
  ],
  loykrathong: (d) => [
    bed(d, "lowpass", 620, 0.4, 0.26, 8, 0.5),
    every(d, 0.7, 1.5, () => { const f = between(4100, 4500); for (let i = 0; i < 5; i++) note(d, f, 0.007, 0.04, [[1, 1]], i * 0.055); }),
    every(d, 2.4, 5.2, () => { const scale = [293.66, 329.63, 369.99, 440, 493.88, 587.33]; for (let i = 0; i < 3; i++) note(d, pick(scale), 0.05, 1.7, STRING, i * 0.26, "triangle"); }),
  ],
};

let desk: (Desk & { master: GainNode }) | null = null;
let current: { scene: SceneId; stops: Stop[]; gain: GainNode } | null = null;
let sleep = 0;

function open() {
  if (desk) return desk;
  const ctx = new AudioContext({ latencyHint: "playback" });
  const master = new GainNode(ctx, { gain: 0 });
  master.connect(ctx.destination);
  return (desk = { ctx, out: master, master, noise: noiseBuffer(ctx) });
}

function change(scene: SceneId) {
  if (!desk || current?.scene === scene) return;
  const { ctx, master, noise } = desk;
  if (current) {
    const old = current;
    old.gain.gain.setTargetAtTime(0, ctx.currentTime, 0.5);
    window.setTimeout(() => { old.stops.forEach((stop) => stop()); old.gain.disconnect(); }, 2500);
  }
  const gain = new GainNode(ctx, { gain: 0 });
  gain.gain.setTargetAtTime(1, ctx.currentTime, 0.8);
  gain.connect(master);
  current = { scene, gain, stops: PLAY[scene]({ ctx, out: gain, noise }) };
}

/** Plays `scene` at `volume`, or fades to silence (null) and lets the engine sleep. */
export function playAmbience(scene: SceneId | null, volume: number) {
  if (typeof AudioContext === "undefined" || (!scene && !desk)) return;
  const { ctx, master } = open();
  clearTimeout(sleep);
  if (scene) {
    change(scene);
    void ctx.resume().catch(() => {});
    master.gain.setTargetAtTime(volume * volume * 0.9, ctx.currentTime, 0.6);
  } else {
    master.gain.setTargetAtTime(0, ctx.currentTime, 0.12);
    sleep = window.setTimeout(() => void ctx.suspend().catch(() => {}), 900);
  }
}
