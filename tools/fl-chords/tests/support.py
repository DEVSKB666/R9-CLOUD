import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)

import fake_flpianoroll  # noqa: E402

sys.modules["flpianoroll"] = fake_flpianoroll

PPQ = 96
# FL Studio numbering: 60 = C5, so a typical bass sits around C3 = 36.
C, Cs, D, Eb, E, F, Fs, G, Ab, A, Bb, B = range(36, 48)


def bass(*notes, ppq=PPQ):
    """notes: (pitch, start in beats, length in beats) -> (pitch, ticks, ticks)."""
    return [(p, int(round(s * ppq)), int(round(l * ppq))) for p, s, l in notes]


def bars(*pitches, beats=4):
    """One whole-bar note per pitch."""
    return bass(*[(p, i * beats, beats) for i, p in enumerate(pitches)])


def per_segment(result):
    """Chord symbol of every segment (not merged)."""
    from r9chords.theory import uses_flats
    flats = uses_flats(result.key.tonic, result.key.mode)
    return [c.name(s.anchor, flats) for c, s in zip(result.chords, result.segments)]
