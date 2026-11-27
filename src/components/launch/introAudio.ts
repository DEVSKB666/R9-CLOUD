/**
 * Intro soundtrack, synthesized live with WebAudio (no audio files, nothing
 * licensed): a retro synthwave groove (pad, arpeggio, bass, gated-reverb drums)
 * over ocean waves, with a riser and boom for the logo, a whoosh + sting for each
 * member, and a crash for the finale. 104 BPM, A minor (Am · F · C · G).
 */
const BPM = 104;
const BEAT = 60 / BPM;
const STORAGE = "r9.intro.sound";

export function introSoundEnabled() {
  try {
    return localStorage.getItem(STORAGE) !== "off";
  } catch {
    return true;
  }
}

export function setIntroSoundEnabled(on: boolean) {
  try {
    localStorage.setItem(STORAGE, on ? "on" : "off");
  } catch {
    /* storage unavailable */
  }
}

const midi = (n: number) => 440 * 2 ** ((n - 69) / 12);
// Chords (MIDI notes): Am, F, C, G.
const CHORDS = [
  [57, 60, 64, 69],
  [53, 57, 60, 65],
  [48, 55, 60, 64],
  [55, 59, 62, 67],
];
const STINGS = [76, 79, 81, 84]; // one note per member, rising

export type IntroAudio = {
  /** Whether sound is actually playing (autoplay may be blocked until a gesture). */
  running: () => boolean;
  resume: () => Promise<boolean>;
  logo: () => void;
  member: (index: number) => void;
  finale: () => void;
  setMuted: (muted: boolean) => void;
  /** Fade out and release everything. */
  stop: (fade?: number) => void;
};

export function createIntroAudio(opts: { calm: boolean; muted: boolean }): IntroAudio | null {
  const Ctx = (globalThis as unknown as { AudioContext?: typeof AudioContext; webkitAudioContext?: typeof AudioContext }).AudioContext
    ?? (globalThis as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
  if (!Ctx) return null;
  let ctx: AudioContext;
  try {
    ctx = new Ctx({ latencyHint: "interactive" });
  } catch {
    return null;
  }
  const t0 = ctx.currentTime + 0.05;
  const master = ctx.createGain();
  master.gain.value = opts.muted ? 0 : 0.55;
  const limiter = ctx.createDynamicsCompressor();
  limiter.threshold.value = -10;
  limiter.ratio.value = 8;
  master.connect(limiter).connect(ctx.destination);

  // Shared reverb (generated impulse) and a ping-pong-ish delay.
  const reverb = ctx.createConvolver();
  const length = Math.floor(ctx.sampleRate * 2.6);
  const impulse = ctx.createBuffer(2, length, ctx.sampleRate);
  for (let c = 0; c < 2; c++) {
    const data = impulse.getChannelData(c);
    for (let i = 0; i < length; i++) data[i] = (Math.random() * 2 - 1) * (1 - i / length) ** 2.4;
  }
  reverb.buffer = impulse;
  const wet = ctx.createGain();
  wet.gain.value = 0.32;
  reverb.connect(wet).connect(master);
  const delay = ctx.createDelay(1);
  delay.delayTime.value = BEAT * 0.75;
  const feedback = ctx.createGain();
  feedback.gain.value = 0.32;
  const delayOut = ctx.createGain();
  delayOut.gain.value = 0.22;
  delay.connect(feedback).connect(delay);
  delay.connect(delayOut).connect(master);

  const noise = ctx.createBuffer(1, ctx.sampleRate * 2, ctx.sampleRate);
  {
    const d = noise.getChannelData(0);
    for (let i = 0; i < d.length; i++) d[i] = Math.random() * 2 - 1;
  }
  const noiseSource = (at: number, dur: number) => {
    const s = ctx.createBufferSource();
    s.buffer = noise;
    s.loop = true;
    s.start(at);
    s.stop(at + dur + 0.05);
    return s;
  };
  const env = (g: GainNode, at: number, peak: number, attack: number, decay: number) => {
    g.gain.setValueAtTime(0.0001, at);
    g.gain.exponentialRampToValueAtTime(peak, at + attack);
    g.gain.exponentialRampToValueAtTime(0.0001, at + attack + decay);
  };

  // --- Ocean waves: filtered noise swelling slowly (always on). ---
  const ocean = ctx.createBufferSource();
  ocean.buffer = noise;
  ocean.loop = true;
  const oceanFilter = ctx.createBiquadFilter();
  oceanFilter.type = "lowpass";
  oceanFilter.frequency.value = 900;
  const oceanGain = ctx.createGain();
  oceanGain.gain.value = 0.05;
  const swell = ctx.createOscillator();
  swell.frequency.value = 0.12;
  const swellDepth = ctx.createGain();
  swellDepth.gain.value = 0.045;
  swell.connect(swellDepth).connect(oceanGain.gain);
  ocean.connect(oceanFilter).connect(oceanGain).connect(master);
  oceanGain.connect(reverb);
  ocean.start(t0);
  swell.start(t0);

  // --- Music bed (scheduled up front; ~12 s). ---
  const bars = 5;
  const voice = (freq: number, at: number, dur: number, type: OscillatorType, gain: number, dest: AudioNode, detune = 0) => {
    const o = ctx.createOscillator();
    o.type = type;
    o.frequency.value = freq;
    o.detune.value = detune;
    const g = ctx.createGain();
    o.connect(g).connect(dest);
    env(g, at, gain, Math.min(0.02, dur / 4), dur);
    o.start(at);
    o.stop(at + dur + 0.1);
  };
  const padFilter = ctx.createBiquadFilter();
  padFilter.type = "lowpass";
  padFilter.frequency.value = opts.calm ? 700 : 1400;
  padFilter.Q.value = 2;
  const padBus = ctx.createGain();
  padBus.gain.value = 1;
  padFilter.connect(padBus);
  padBus.connect(master);
  padBus.connect(reverb);
  const arpBus = ctx.createGain();
  arpBus.gain.value = opts.calm ? 0 : 1;
  arpBus.connect(master);
  arpBus.connect(delay);
  const drumBus = ctx.createGain();
  drumBus.gain.value = opts.calm ? 0 : 1;
  drumBus.connect(master);
  const musicStart = t0 + (opts.calm ? 0 : BEAT * 2); // drums/arp after the logo riser starts
  for (let bar = 0; bar < bars; bar++) {
    const chord = CHORDS[bar % CHORDS.length];
    const barAt = t0 + bar * BEAT * 4;
    // Pad: two detuned saws per note, slow attack.
    for (const n of chord) {
      for (const d of [-9, 9]) {
        const o = ctx.createOscillator();
        o.type = "sawtooth";
        o.frequency.value = midi(n);
        o.detune.value = d;
        const g = ctx.createGain();
        g.gain.setValueAtTime(0.0001, barAt);
        g.gain.exponentialRampToValueAtTime(0.028, barAt + 0.6);
        g.gain.setValueAtTime(0.028, barAt + BEAT * 4 - 0.25);
        g.gain.exponentialRampToValueAtTime(0.0001, barAt + BEAT * 4 + 0.2);
        o.connect(g).connect(padFilter);
        o.start(barAt);
        o.stop(barAt + BEAT * 4 + 0.3);
      }
    }
    if (barAt + BEAT * 4 < musicStart) continue;
    // Bass: root on eighths.
    for (let e = 0; e < 8; e++) {
      const at = barAt + e * (BEAT / 2);
      if (at < musicStart) continue;
      voice(midi(chord[0] - 24), at, BEAT / 2.4, "sawtooth", 0.11, drumBus);
    }
    // Arpeggio: sixteenths up the chord, an octave above.
    for (let s = 0; s < 16; s++) {
      const at = barAt + s * (BEAT / 4);
      if (at < musicStart) continue;
      voice(midi(chord[s % 4] + 12), at, BEAT / 4.5, "square", 0.035, arpBus);
    }
    // Drums: kick on every beat, gated-reverb snare on 2 and 4.
    for (let b = 0; b < 4; b++) {
      const at = barAt + b * BEAT;
      if (at < musicStart) continue;
      const k = ctx.createOscillator();
      const kg = ctx.createGain();
      k.frequency.setValueAtTime(150, at);
      k.frequency.exponentialRampToValueAtTime(42, at + 0.12);
      env(kg, at, 0.6, 0.004, 0.22);
      k.connect(kg).connect(drumBus);
      k.start(at);
      k.stop(at + 0.3);
      if (b % 2 === 1) {
        const n = noiseSource(at, 0.25);
        const f = ctx.createBiquadFilter();
        f.type = "highpass";
        f.frequency.value = 1200;
        const g = ctx.createGain();
        env(g, at, 0.22, 0.003, 0.18);
        n.connect(f).connect(g);
        g.connect(drumBus);
        g.connect(reverb);
      }
    }
  }

  const fx = ctx.createGain();
  fx.connect(master);
  fx.connect(reverb);

  return {
    running: () => ctx.state === "running",
    resume: async () => {
      try {
        await ctx.resume();
      } catch {
        /* blocked until a gesture */
      }
      return ctx.state === "running";
    },
    logo() {
      const at = ctx.currentTime;
      // Riser: noise through a rising bandpass, into a boom.
      const n = noiseSource(at, 1.3);
      const f = ctx.createBiquadFilter();
      f.type = "bandpass";
      f.Q.value = 6;
      f.frequency.setValueAtTime(300, at);
      f.frequency.exponentialRampToValueAtTime(6000, at + 1.1);
      const g = ctx.createGain();
      g.gain.setValueAtTime(0.0001, at);
      g.gain.exponentialRampToValueAtTime(0.35, at + 1.05);
      g.gain.exponentialRampToValueAtTime(0.0001, at + 1.2);
      n.connect(f).connect(g).connect(fx);
      const boomAt = at + 1.12;
      const b = ctx.createOscillator();
      b.frequency.setValueAtTime(110, boomAt);
      b.frequency.exponentialRampToValueAtTime(32, boomAt + 0.9);
      const bg = ctx.createGain();
      env(bg, boomAt, 0.9, 0.005, 1.4);
      b.connect(bg).connect(fx);
      b.start(boomAt);
      b.stop(boomAt + 1.6);
      const crack = noiseSource(boomAt, 0.4);
      const cg = ctx.createGain();
      env(cg, boomAt, 0.3, 0.002, 0.35);
      crack.connect(cg).connect(fx);
      // Shimmer chord on the light sweep.
      for (const note of [81, 84, 88]) voice(midi(note), at + 1.6, 1.4, "triangle", 0.05, delay);
    },
    member(index) {
      const at = ctx.currentTime;
      const n = noiseSource(at, 0.5);
      const f = ctx.createBiquadFilter();
      f.type = "bandpass";
      f.Q.value = 3;
      f.frequency.setValueAtTime(800, at);
      f.frequency.exponentialRampToValueAtTime(5000, at + 0.35);
      const g = ctx.createGain();
      env(g, at, 0.18, 0.15, 0.3);
      n.connect(f).connect(g).connect(fx);
      // Bell-ish sting (FM).
      const carrier = ctx.createOscillator();
      const mod = ctx.createOscillator();
      const modGain = ctx.createGain();
      carrier.frequency.value = midi(STINGS[index % STINGS.length]);
      mod.frequency.value = carrier.frequency.value * 3.5;
      modGain.gain.value = carrier.frequency.value * 2;
      mod.connect(modGain).connect(carrier.frequency);
      const sg = ctx.createGain();
      env(sg, at + 0.12, 0.12, 0.004, 1.1);
      carrier.connect(sg);
      sg.connect(fx);
      sg.connect(delay);
      carrier.start(at + 0.12);
      mod.start(at + 0.12);
      carrier.stop(at + 1.4);
      mod.stop(at + 1.4);
    },
    finale() {
      const at = ctx.currentTime;
      const n = noiseSource(at, 2.2);
      const f = ctx.createBiquadFilter();
      f.type = "highpass";
      f.frequency.value = 3500;
      const g = ctx.createGain();
      env(g, at + 0.45, 0.22, 0.004, 2);
      n.connect(f).connect(g).connect(fx);
      for (const note of [57, 64, 69, 72, 76]) voice(midi(note), at + 0.45, 2.2, "sawtooth", 0.035, padFilter);
    },
    setMuted(muted) {
      master.gain.cancelScheduledValues(ctx.currentTime);
      master.gain.setTargetAtTime(muted ? 0 : 0.55, ctx.currentTime, 0.05);
    },
    stop(fade = 0.5) {
      const now = ctx.currentTime;
      master.gain.cancelScheduledValues(now);
      master.gain.setValueAtTime(master.gain.value, now);
      master.gain.linearRampToValueAtTime(0, now + fade);
      window.setTimeout(() => void ctx.close().catch(() => {}), (fade + 0.2) * 1000);
    },
  };
}
