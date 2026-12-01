export interface MidiNote {
  pitch: number;
  start: number;
  length: number;
  track: number;
}

export interface MidiPreview {
  ticks: number;
  ticksPerBeat: number;
  tracks: string[];
  notes: MidiNote[];
  tempo: [number, number][];
  meter: [number, number, number][];
  truncated: boolean;
}

interface MeterSegment {
  start: number;
  end: number;
  firstBar: number;
  numerator: number;
  denominator: number;
  beat: number;
  length: number;
}

function eventsAtTicks<T extends [number, ...number[]]>(events: T[]) {
  // The parser orders format-1 tracks by track number. Prefer the conductor
  // track when multiple tracks supply conflicting events at the same tick.
  const ticks = new Map<number, T>();
  for (const event of events) {
    if (!ticks.has(event[0])) ticks.set(event[0], event);
  }
  return [...ticks.values()].sort((a, b) => a[0] - b[0]);
}

function endBeat(midi: MidiPreview) {
  return midi.notes.reduce((end, note) => Math.max(end, note.start + note.length), midi.ticks)
    / midi.ticksPerBeat;
}

function lastAtOrBefore<T>(items: T[], until: number, position: (item: T) => number) {
  let low = 0;
  let high = items.length;
  while (low < high) {
    const middle = Math.floor((low + high) / 2);
    if (position(items[middle]) <= until) low = middle + 1;
    else high = middle;
  }
  return items[low - 1] as T | undefined;
}

export function midiTimeline(midi: MidiPreview, reference?: MidiPreview) {
  const end = Math.max(endBeat(midi), reference ? endBeat(reference) : 0);
  const meters = eventsAtTicks(midi.meter).filter(([tick]) => tick === 0 || tick / midi.ticksPerBeat < end);
  if (meters[0]?.[0] !== 0) meters.unshift([0, 4, 4]);
  let bars = 0;
  const segments = meters.map(([tick, numerator, denominator], index): MeterSegment => {
    const start = tick / midi.ticksPerBeat;
    const next = meters[index + 1];
    const beat = 4 / denominator;
    const length = numerator * beat;
    const firstBar = bars;
    bars += Math.max(1, Math.ceil(((next ? next[0] : end * midi.ticksPerBeat) - tick) / (length * midi.ticksPerBeat) - 1e-10));
    return { start, end: next ? next[0] / midi.ticksPerBeat : start + (bars - firstBar) * length,
      firstBar, numerator, denominator, beat, length };
  });
  const tempo = eventsAtTicks(midi.tempo).map(([tick, micros]) => ({
    beat: tick / midi.ticksPerBeat,
    bpm: 60_000_000 / micros,
  }));
  return {
    bars,
    tempo,
    tempoAt: (beat: number) => lastAtOrBefore(tempo, beat, segment => segment.beat),
    bar: (index: number) => {
      const segment = lastAtOrBefore(segments, index, s => s.firstBar) ?? segments[0];
      const start = segment.start + (index - segment.firstBar) * segment.length;
      return { ...segment, start, end: Math.min(segment.end, start + segment.length) };
    },
  };
}
