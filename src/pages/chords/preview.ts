/**
 * Listen before sending to a DAW: a small WebAudio sketch of the bass (a warm
 * sub) and the chords (two detuned saws through a low-pass, like a soft pad).
 * Note numbers are MIDI (FL Studio labels 60 as C5; it sounds at 261.6 Hz).
 */
import type { Result } from "../../lib/chords/engine";

const freq = (note: number) => 440 * 2 ** ((note - 69) / 12);

export class ChordPreview {
  private ctx: AudioContext | null = null;
  private master: GainNode | null = null;
  private startedAt = 0;
  private length = 0;
  private stopTimer = 0;
  onEnd: (() => void) | null = null;

  get playing() {
    return this.master !== null;
  }

  /** Seconds since playback started, or -1 when stopped. */
  position() {
    return this.ctx && this.master ? this.ctx.currentTime - this.startedAt : -1;
  }

  duration() {
    return this.length;
  }

  play(result: Result, bpm: number, withBass = true) {
    this.stop();
    if (!result.events.length) return;
    const Ctor = window.AudioContext ?? (window as unknown as { webkitAudioContext: typeof AudioContext }).webkitAudioContext;
    if (!Ctor) return;
    this.ctx ??= new Ctor();
    const ctx = this.ctx;
    void ctx.resume();
    const secondsPerTick = 60 / bpm / result.ppq;
    const master = ctx.createGain();
    master.gain.value = 0.9;
    const compressor = ctx.createDynamicsCompressor();
    compressor.threshold.value = -14;
    master.connect(compressor).connect(ctx.destination);
    this.master = master;
    const t0 = ctx.currentTime + 0.06;
    this.startedAt = t0;

    const padFilter = ctx.createBiquadFilter();
    padFilter.type = "lowpass";
    padFilter.frequency.value = 2200;
    padFilter.Q.value = 0.4;
    padFilter.connect(master);

    let end = 0;
    for (const e of result.events) {
      const start = t0 + e.time * secondsPerTick;
      const stop = start + Math.max(0.05, e.length * secondsPerTick);
      end = Math.max(end, stop);
      const voice = ctx.createGain();
      const level = 0.05 * e.velocity;
      voice.gain.setValueAtTime(0, start);
      voice.gain.linearRampToValueAtTime(level, start + 0.025);
      voice.gain.setTargetAtTime(level * 0.7, start + 0.08, 0.25);
      voice.gain.setTargetAtTime(0, stop, 0.08);
      voice.connect(padFilter);
      for (const detune of [-7, 7]) {
        const osc = ctx.createOscillator();
        osc.type = "sawtooth";
        osc.frequency.value = freq(e.pitch);
        osc.detune.value = detune;
        osc.connect(voice);
        osc.start(start);
        osc.stop(stop + 0.5);
      }
    }
    if (withBass) {
      const bassFilter = ctx.createBiquadFilter();
      bassFilter.type = "lowpass";
      bassFilter.frequency.value = 520;
      bassFilter.connect(master);
      for (const [pitch, time, length] of result.bass) {
        const start = t0 + time * secondsPerTick;
        const stop = start + Math.max(0.05, length * secondsPerTick);
        end = Math.max(end, stop);
        const voice = ctx.createGain();
        voice.gain.setValueAtTime(0, start);
        voice.gain.linearRampToValueAtTime(0.32, start + 0.01);
        voice.gain.setTargetAtTime(0, stop - 0.02, 0.05);
        voice.connect(bassFilter);
        const osc = ctx.createOscillator();
        osc.type = "triangle";
        osc.frequency.value = freq(pitch);
        osc.connect(voice);
        osc.start(start);
        osc.stop(stop + 0.3);
      }
    }
    this.length = end - t0;
    this.stopTimer = window.setTimeout(() => {
      this.stop();
      this.onEnd?.();
    }, (this.length + 0.4) * 1000);
  }

  stop() {
    window.clearTimeout(this.stopTimer);
    if (this.master && this.ctx) {
      const master = this.master;
      master.gain.setTargetAtTime(0, this.ctx.currentTime, 0.03);
      window.setTimeout(() => master.disconnect(), 200);
    }
    this.master = null;
  }

  dispose() {
    this.stop();
    void this.ctx?.close();
    this.ctx = null;
  }
}
