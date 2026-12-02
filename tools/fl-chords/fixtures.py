#!/usr/bin/env python3
"""Generate parity fixtures: the Python engine's output for many basslines and
settings, which the app's TypeScript port (src/lib/chords) must reproduce
exactly. Run after changing the engine:

    python3 tools/fl-chords/fixtures.py
"""

import json
import os
import random
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

from r9chords.engine import Options, run  # noqa: E402
from r9chords.rhythm import RHYTHMS  # noqa: E402
from r9chords.styles import STYLE_NAMES  # noqa: E402
from r9chords.theory import uses_flats  # noqa: E402
from r9chords.voicing import VOICING_MODES  # noqa: E402

OUTPUT = os.path.join(HERE, "..", "..", "src", "lib", "chords", "fixtures.json")
PPQ = 96
C, Cs, D, Eb, E, F, Fs, G, Ab, A, Bb, B = range(36, 48)


def bass(*notes, ppq=PPQ):
    return [[p, int(round(s * ppq)), int(round(l * ppq))] for p, s, l in notes]


def bars(*pitches):
    return bass(*[(p, i * 4, 4) for i, p in enumerate(pitches)])


LINES = {
    "pop": bars(C, G - 12, A - 12, F - 12),
    "edm": bars(A - 12, F - 12, C, G - 12),
    "cliche": bass((C, 0, 2), (B - 12, 2, 2), (A - 12, 4, 2), (G - 12, 6, 2)),
    "walking": bass(*[(p, i, 1) for i, p in enumerate([C, E, G, A, F, A, C + 12, A, D, F, A, C + 12, G - 12, B - 12, D, F])]),
    "pedal": bass((C, 0, 16)),
    "anticipation": bass((F, 0, 3.5), (C, 3.5, 4.5), (G - 12, 8, 3.5), (A - 12, 11.5, 4.5)),
    "chromatic": bars(C, Cs, D, G - 12),
    "flat": bars(F, Bb - 12, C, F),
    "eighths": bass(*[(A - 12 if i < 8 else F - 12, i * 0.5, 0.5) for i in range(16)]),
    "trap": bass((A - 12, 0, 0.75), (A - 12, 1.5, 0.5), (A - 12, 2.5, 1.5), (F - 12, 4, 0.75), (F - 12, 5.5, 2.5)),
}


def case(name, notes, options, ppq=PPQ, tsnum=4, tsden=4, fl_root=None, fl_helper=None):
    result = run([tuple(n) for n in notes], ppq=ppq, tsnum=tsnum, tsden=tsden, options=Options(**options),
                 fl_root=fl_root, fl_helper=fl_helper)
    flats = uses_flats(result.key.tonic, result.key.mode) if result.key else False
    return {
        "name": name,
        "input": {"notes": notes, "ppq": ppq, "tsnum": tsnum, "tsden": tsden, "options": options,
                  "flRoot": fl_root, "flHelper": fl_helper},
        "expected": {
            "key": [result.key.tonic, result.key.mode] if result.key else None,
            "symbols": [c.name(s.anchor, flats) for c, s in zip(result.chords, result.segments)],
            "names": [[t, n] for t, n in result.names],
            "voicings": [list(v) for v in result.voicings],
            "events": [[e.pitch, e.time, e.length, round(e.velocity, 12)] for e in result.events],
        },
    }


def main():
    cases = []
    for line_name, notes in LINES.items():
        for style in STYLE_NAMES:
            cases.append(case("%s/%s" % (line_name, style), notes, {"style": style}))
        for spice in (0.0, 0.5, 0.8, 1.0):
            cases.append(case("%s/spice %.1f" % (line_name, spice), notes, {"style": "Pop", "spice": spice}))
        for variation in (1, 2, 5, 9):
            cases.append(case("%s/variation %d" % (line_name, variation), notes, {"variation": variation}))
    for voicing in VOICING_MODES:
        for voices in (3, 4, 6):
            cases.append(case("voicing %s/%d" % (voicing, voices), LINES["pop"], {"voicing": voicing, "voices": voices}))
    for rhythm in RHYTHMS:
        cases.append(case("rhythm %s" % rhythm, LINES["trap"], {"rhythm": rhythm, "humanize": 0.7}))
    for change in ("note", "beat", "2beats", "bar", "2bars"):
        cases.append(case("change %s" % change, LINES["walking"], {"change": change}))
    for ext in ("triads", "7ths", "9ths"):
        cases.append(case("extensions %s" % ext, LINES["edm"], {"extensions": ext, "style": "R&B / Neo-Soul"}))
    for line_name in ("chromatic", "walking", "edm", "anticipation"):
        for spice in (0.0, 1.0):
            cases.append(case("strict key %s/spice %.0f" % (line_name, spice), LINES[line_name],
                              {"strict_key": True, "spice": spice, "rhythm": "Follow bass"}))
    for mood in (-1.0, 1.0):
        cases.append(case("mood %.0f" % mood, LINES["edm"], {"mood": mood}))
    cases.append(case("user key", LINES["walking"], {"key_root": 9, "key_mode": "dorian"}))
    cases.append(case("user root only", LINES["walking"], {"key_root": 2}))
    cases.append(case("user mode only", LINES["walking"], {"key_mode": "minor"}))
    cases.append(case("fl dorian", bars(D, G - 12, A - 12, D), {"style": "Pop"}, fl_root=2,
                      fl_helper="0,1,0,1,0,0,1,0,1,0,1,0"))
    cases.append(case("fl pentatonic", LINES["edm"], {}, fl_root=9, fl_helper="0,1,0,1,0,1,1,0,1,0,1,1"))
    cases.append(case("3/4", bass((C, 0, 3), (F, 3, 3), (G - 12, 6, 3), (C, 9, 3)), {}, tsnum=3))
    cases.append(case("6/8 ppq 480", bass((A - 12, 0, 3), (F - 12, 3, 3), ppq=480), {}, ppq=480, tsnum=6, tsden=8))
    cases.append(case("register low", LINES["pop"], {"register": 52}))
    cases.append(case("register high", LINES["pop"], {"register": 80}))
    rng = random.Random(42)
    for i in range(25):
        notes, t = [], 0
        for _ in range(rng.randint(4, 24)):
            length = rng.choice((0.5, 1, 1, 2, 4))
            notes.append([rng.randint(28, 52), int(t * PPQ), int(length * PPQ)])
            t += length if rng.random() > 0.2 else length / 2
        options = {"style": rng.choice(STYLE_NAMES), "spice": round(rng.random(), 2), "mood": round(rng.uniform(-1, 1), 2),
                   "variation": rng.randint(0, 4), "voicing": rng.choice(VOICING_MODES), "rhythm": rng.choice(RHYTHMS),
                   "voices": rng.randint(3, 6), "change": rng.choice(("auto", "note", "beat", "2beats", "bar"))}
        cases.append(case("random %d" % i, notes, options))
    with open(OUTPUT, "w", encoding="utf-8") as f:
        json.dump(cases, f, separators=(",", ":"))
    print("Wrote %d cases to %s" % (len(cases), os.path.relpath(OUTPUT)))


if __name__ == "__main__":
    main()
