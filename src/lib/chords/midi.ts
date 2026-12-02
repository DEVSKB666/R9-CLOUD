/**
 * Minimal Standard MIDI File reader and writer (formats 0 and 1).
 * Reading: every note of every track and channel, note-ons paired with
 * note-offs first in, first out (velocity 0 counts as note-off), plus PPQ and
 * the first time signature. Writing: one track with a name, time signature,
 * optional tempo and the notes.
 */
import type { RawNote } from "./segment";

export interface MidiFile {
  ppq: number;
  tsnum: number;
  tsden: number;
  bpm: number | null;
  notes: RawNote[];
  velocities: number[];
}

class Reader {
  pos = 0;
  constructor(private bytes: Uint8Array) {}
  get done() {
    return this.pos >= this.bytes.length;
  }
  u8() {
    if (this.pos >= this.bytes.length) throw new Error("MIDI file ends unexpectedly");
    return this.bytes[this.pos++];
  }
  u16() {
    return (this.u8() << 8) | this.u8();
  }
  u32() {
    return ((this.u8() << 24) >>> 0) + (this.u8() << 16) + (this.u8() << 8) + this.u8();
  }
  text(n: number) {
    let s = "";
    for (let i = 0; i < n; i++) s += String.fromCharCode(this.u8());
    return s;
  }
  vlq() {
    let value = 0;
    for (let i = 0; i < 4; i++) {
      const b = this.u8();
      value = (value << 7) | (b & 0x7f);
      if (!(b & 0x80)) return value;
    }
    throw new Error("Invalid MIDI length");
  }
}

export function readMidi(data: Uint8Array): MidiFile {
  const r = new Reader(data);
  if (r.text(4) !== "MThd") throw new Error("Not a MIDI file");
  const headerLength = r.u32();
  const format = r.u16();
  const trackCount = r.u16();
  const division = r.u16();
  r.pos += headerLength - 6;
  if (format > 1) throw new Error("MIDI format 2 is not supported");
  if (division & 0x8000) throw new Error("SMPTE-timed MIDI files are not supported");
  const result: MidiFile = { ppq: division || 96, tsnum: 4, tsden: 4, bpm: null, notes: [], velocities: [] };
  let timeSignatureSeen = false;
  for (let track = 0; track < trackCount && !r.done; track++) {
    const id = r.text(4);
    const length = r.u32();
    const end = r.pos + length;
    if (id !== "MTrk") {
      r.pos = end;
      continue;
    }
    let tick = 0;
    let status = 0;
    const open = new Map<number, [number, number][]>(); // channel*128+pitch -> [start, velocity]
    while (r.pos < end) {
      tick += r.vlq();
      let byte = r.u8();
      if (byte < 0x80) {
        if (!status) throw new Error("Invalid MIDI running status");
        r.pos -= 1;
        byte = status;
      }
      if (byte === 0xff) {
        const type = r.u8();
        const len = r.vlq();
        const start = r.pos;
        if (type === 0x58 && len >= 2 && !timeSignatureSeen) {
          result.tsnum = r.u8() || 4;
          result.tsden = 2 ** r.u8() || 4;
          timeSignatureSeen = true;
        } else if (type === 0x51 && len === 3 && result.bpm === null) {
          const micro = (r.u8() << 16) | (r.u8() << 8) | r.u8();
          if (micro) result.bpm = Math.round((60000000 / micro) * 100) / 100;
        }
        r.pos = start + len;
        if (type === 0x2f) break;
        continue;
      }
      if (byte === 0xf0 || byte === 0xf7) {
        r.pos += r.vlq();
        continue;
      }
      status = byte;
      const kind = byte & 0xf0;
      const channel = byte & 0x0f;
      if (kind === 0xc0 || kind === 0xd0) {
        r.u8();
        continue;
      }
      const a = r.u8();
      const b = r.u8();
      const key = channel * 128 + a;
      if (kind === 0x90 && b > 0) {
        if (!open.has(key)) open.set(key, []);
        open.get(key)!.push([tick, b]);
      } else if (kind === 0x80 || (kind === 0x90 && b === 0)) {
        const started = open.get(key)?.shift();
        if (started && tick > started[0]) {
          result.notes.push([a, started[0], tick - started[0]]);
          result.velocities.push(started[1] / 127);
        }
      }
    }
    r.pos = end;
  }
  const order = result.notes.map((_, i) => i).sort((x, y) => result.notes[x][1] - result.notes[y][1] || result.notes[x][0] - result.notes[y][0]);
  result.notes = order.map((i) => result.notes[i]);
  result.velocities = order.map((i) => result.velocities[i]);
  return result;
}

export interface WriteNote {
  pitch: number;
  time: number;
  length: number;
  velocity: number;
}

function vlq(value: number): number[] {
  const out = [value & 0x7f];
  value >>>= 7;
  while (value > 0) {
    out.unshift((value & 0x7f) | 0x80);
    value >>>= 7;
  }
  return out;
}

export function writeMidi(
  notes: WriteNote[],
  { ppq = 96, tsnum = 4, tsden = 4, bpm = null as number | null, name = "R9 Chords" } = {},
): Uint8Array {
  const events: [number, number, number[]][] = []; // tick, order (offs first), bytes
  for (const n of notes) {
    const pitch = Math.max(0, Math.min(127, Math.round(n.pitch)));
    const velocity = Math.max(1, Math.min(127, Math.round(n.velocity * 127)));
    const start = Math.max(0, Math.round(n.time));
    const end = start + Math.max(1, Math.round(n.length));
    events.push([start, 1, [0x90, pitch, velocity]]);
    events.push([end, 0, [0x80, pitch, 0]]);
  }
  events.sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  const body: number[] = [];
  const nameBytes = Array.from(new TextEncoder().encode(name));
  body.push(0x00, 0xff, 0x03, ...vlq(nameBytes.length), ...nameBytes);
  body.push(0x00, 0xff, 0x58, 0x04, tsnum, Math.max(0, Math.round(Math.log2(tsden))), 24, 8);
  if (bpm && bpm > 0) {
    const micro = Math.round(60000000 / bpm);
    body.push(0x00, 0xff, 0x51, 0x03, (micro >> 16) & 0xff, (micro >> 8) & 0xff, micro & 0xff);
  }
  let last = 0;
  for (const [tick, , bytes] of events) {
    body.push(...vlq(tick - last), ...bytes);
    last = tick;
  }
  body.push(0x00, 0xff, 0x2f, 0x00);
  const header = [0x4d, 0x54, 0x68, 0x64, 0, 0, 0, 6, 0, 0, 0, 1, (ppq >> 8) & 0xff, ppq & 0xff];
  const length = body.length;
  const track = [0x4d, 0x54, 0x72, 0x6b, (length >>> 24) & 0xff, (length >>> 16) & 0xff, (length >>> 8) & 0xff, length & 0xff];
  return new Uint8Array([...header, ...track, ...body]);
}
