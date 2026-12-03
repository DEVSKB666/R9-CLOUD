"""Learn the bass key profiles in r9chords/key.py from POP909 and measure them.

POP909 (MIT, https://github.com/music-x-lab/POP909-Dataset): 909 pop songs with
a piano part and hand-checked chord and key labels. The bass is the lowest
piano note at each onset below C4.

    pip install mido
    python3 keymodel.py /path/to/POP909-Dataset/POP909

Songs 1-700 train the profiles; 701-909 measure them on 4- and 8-bar windows:
how often the chord's major/minor is right when its root is right.
"""

import bisect
import collections
import math
import os
import sys

import mido

from r9chords.engine import Options, run
from r9chords.key import bass_histogram
from r9chords.rhythm import spans
from r9chords.segment import Timing, reduce_bass

STEPS = {"C": 0, "D": 2, "E": 4, "F": 5, "G": 7, "A": 9, "B": 11}


def pitch_class(name):
    value = STEPS[name[0]]
    for ch in name[1:]:
        value += 1 if ch == "#" else -1 if ch == "b" else 0
    return value % 12


def load(folder):
    mid = mido.MidiFile(os.path.join(folder, os.path.basename(folder) + ".mid"))
    ppq = mid.ticks_per_beat
    tempos = [(0, 500000)]
    notes = []
    for track in mid.tracks:
        t, held = 0, {}
        for msg in track:
            t += msg.time
            if msg.type == "set_tempo":
                tempos.append((t, msg.tempo))
            elif track.name.strip().upper() == "PIANO":
                if msg.type == "note_on" and msg.velocity > 0:
                    held[msg.note] = t
                elif msg.type in ("note_on", "note_off") and msg.note in held:
                    start = held.pop(msg.note)
                    notes.append((msg.note, start, t - start))
    tempos.sort()
    seconds = [0.0]
    for (t0, tempo), (t1, _) in zip(tempos, tempos[1:]):
        seconds.append(seconds[-1] + (t1 - t0) * tempo / 1e6 / ppq)

    def tick(sec):
        i = max(0, bisect.bisect_right(seconds, sec) - 1)
        return int(round(tempos[i][0] + (sec - seconds[i]) * 1e6 / tempos[i][1] * ppq))

    chords = []
    for line in open(os.path.join(folder, "chord_midi.txt")):
        start, end, label = line.split()
        if label == "N":
            continue
        root, quality = label.split(":")
        quality = "min" if quality.startswith("min") else "maj" if quality.startswith(("maj", "7", "9")) else None
        if quality:
            chords.append((tick(float(start)), tick(float(end)), pitch_class(root), quality))
    tonic, mode = open(os.path.join(folder, "key_audio.txt")).read().split()[2].split(":")
    by_onset = collections.defaultdict(list)
    for note in notes:
        by_onset[note[1]].append(note)
    bass = [min(group) for _, group in sorted(by_onset.items()) if min(group)[0] < 60]
    return ppq, bass, chords, (pitch_class(tonic), "major" if mode.startswith("maj") else "minor")


def train(songs):
    profile = {m: [1e-3] * 12 for m in ("major", "minor")}
    first = {m: [1e-3] * 12 for m in ("major", "minor")}
    modes = collections.Counter()
    for ppq, bass, _, (tonic, mode) in songs:
        notes = reduce_bass(bass)
        if not notes:
            continue
        timing = Timing(ppq, 4, 4)
        hist = bass_histogram(notes, timing.beat, timing.metric)
        total = sum(hist)
        for pc in range(12):
            profile[mode][(pc - tonic) % 12] += hist[pc] / total
        first[mode][(notes[0].pitch - tonic) % 12] += 1
        modes[mode] += 1
    for table, floor in ((profile, 0.002), (first, 0.005)):
        for mode, row in table.items():
            row = [v / sum(row) for v in row]
            row = [max(v, floor) for v in row]
            table[mode] = [round(v / sum(row), 4) for v in row]
    return profile, first, round(modes["major"] / float(sum(modes.values())), 2)


def measure(songs, bars):
    hits = collections.Counter()
    for ppq, bass, chords, _ in songs:
        window = bars * 4 * ppq
        end = max([t + l for _, t, l in bass] or [0])
        for start in range(0, end, window):
            part = [(p, t - start, min(l, start + window - t)) for p, t, l in bass if start <= t < start + window]
            if len(part) < 4:
                continue
            result = run(part, ppq=ppq, options=Options(style="Basic"))
            starts = [s for s, _ in spans(result.segments)]
            for c0, c1, root, quality in chords:
                mid = (c0 + c1) // 2 - start
                i = bisect.bisect_right(starts, mid) - 1
                if 0 <= mid < window and i >= 0 and result.chords[i].root == root:
                    hits["root"] += 1
                    hits["quality"] += result.chords[i].quality == quality
    return 100.0 * hits["quality"] / max(1, hits["root"])


def main():
    root = sys.argv[1]
    songs = [load(os.path.join(root, d)) for d in sorted(os.listdir(root)) if d.isdigit()]
    profile, first, prior = train(songs[:700])
    for name, row in (("BASS_MAJOR", profile["major"]), ("BASS_MINOR", profile["minor"]),
                      ("FIRST_MAJOR", first["major"]), ("FIRST_MINOR", first["minor"])):
        print("%s = %s" % (name, tuple(row)))
    print("PRIOR_MAJOR = %s" % prior)
    for bars in (4, 8):
        print("%d bars: major/minor right when the root is right: %.1f%%" % (bars, measure(songs[700:], bars)))


if __name__ == "__main__":
    main()
