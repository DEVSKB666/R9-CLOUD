"""Key detection for a bassline.

Order of trust: the user's explicit choice, then the scale set in FL Studio's
piano roll (snap to scale), then Krumhansl-Kessler correlation over the bass
(ported from crates/library/src/audio.rs, fed with note durations instead of FFT
peaks).
"""

from .theory import SCALES

KK_MAJOR = (6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88)
KK_MINOR = (6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17)
MODE_ORDER = ("major", "minor", "dorian", "mixolydian", "phrygian", "harmonic minor", "lydian")


class Key(object):
    __slots__ = ("tonic", "mode", "confident", "source")

    def __init__(self, tonic, mode, confident=True, source="detected"):
        self.tonic = tonic % 12
        self.mode = mode
        self.confident = confident
        self.source = source

    def __repr__(self):
        return "Key(%d %s)" % (self.tonic, self.mode)


def _pearson(xs, ys):
    n = len(xs)
    mx = sum(xs) / n
    my = sum(ys) / n
    sxy = sum((x - mx) * (y - my) for x, y in zip(xs, ys))
    sxx = sum((x - mx) ** 2 for x in xs)
    syy = sum((y - my) ** 2 for y in ys)
    if sxx <= 0 or syy <= 0:
        return 0.0
    return sxy / (sxx * syy) ** 0.5


def bass_histogram(notes, beat_ticks, metric):
    """12 pitch-class weights: duration in beats x metric weight of the onset."""
    hist = [0.0] * 12
    for note in notes:
        hist[note.pitch % 12] += (note.length / float(beat_ticks)) * (0.5 + metric(note.onset))
    return hist


def detect(notes, beat_ticks, metric):
    hist = bass_histogram(notes, beat_ticks, metric)
    if not notes or sum(hist) <= 0:
        return Key(0, "major", confident=False)
    first = notes[0].pitch % 12
    last = notes[-1].pitch % 12
    scores = []
    for tonic in range(12):
        for mode, profile in (("major", KK_MAJOR), ("minor", KK_MINOR)):
            rotated = [profile[(pc - tonic) % 12] for pc in range(12)]
            score = _pearson(hist, rotated)
            if first == tonic:
                score += 0.06
            if last == tonic:
                score += 0.06
            scores.append((score, tonic, mode))
    scores.sort(key=lambda s: (-s[0], s[1], s[2]))
    best, second = scores[0], scores[1]
    confident = best[0] >= 0.65 and best[0] - second[0] >= 0.08
    if confident:
        return Key(best[1], best[2], True)
    # Ambiguous (often a major key and its relative minor, Camelot neighbours):
    # a bassline usually states the tonic first, otherwise trust the heaviest root.
    close = [s for s in scores if best[0] - s[0] <= 0.1]
    for score, tonic, mode in close:
        if tonic == first:
            return Key(tonic, mode, False)
    tonic, mode = max(close, key=lambda s: (hist[s[1]], s[0]))[1:]
    return Key(tonic, mode, False)


def from_fl_scale(root, helper):
    """FL's snap-to-scale: root (C = 0) and a C-aligned "0,1,0,..." string where
    0 means in scale. Returns a Key, or None when no usable scale is set."""
    if root is None or not helper:
        return None
    try:
        flags = [int(v) for v in str(helper).replace(" ", "").split(",") if v != ""]
    except ValueError:
        return None
    if len(flags) != 12:
        return None
    members = frozenset(pc for pc, flag in enumerate(flags) if flag == 0)
    if len(members) in (0, 12):
        return None
    root = int(root) % 12
    best = None
    for mode in MODE_ORDER:
        pcs = frozenset((root + s) % 12 for s in SCALES[mode])
        if pcs == members:
            return Key(root, mode, True, "fl")
        if members <= pcs:  # e.g. a pentatonic scale inside this mode
            fit = len(pcs - members)
            if best is None or fit < best[0]:
                best = (fit, mode)
    if best is not None:
        return Key(root, best[1], True, "fl")
    # Unusual scale: the closest seven-note mode.
    mode = min(MODE_ORDER, key=lambda m: len(members ^ frozenset((root + s) % 12 for s in SCALES[m])))
    return Key(root, mode, True, "fl")


def resolve(notes, beat_ticks, metric, root_choice=None, mode_choice=None, fl_root=None, fl_helper=None):
    """root_choice: 0-11 or None (auto). mode_choice: a SCALES name or None."""
    if root_choice is not None and mode_choice is not None:
        return Key(root_choice, mode_choice, True, "user")
    if root_choice is None and mode_choice is None:
        fl = from_fl_scale(fl_root, fl_helper)
        if fl is not None:
            return fl
    detected = detect(notes, beat_ticks, metric)
    hist = bass_histogram(notes, beat_ticks, metric)
    if root_choice is not None:
        # Tonic given: pick the mode the bass agrees with most.
        mode = max(("major", "minor"), key=lambda m: sum(hist[(root_choice + s) % 12] for s in SCALES[m]))
        return Key(root_choice, mode, True, "user")
    if mode_choice is not None:
        tonic = max(range(12), key=lambda t: (sum(hist[(t + s) % 12] for s in SCALES[mode_choice]) + 0.5 * hist[t], t == detected.tonic))
        return Key(tonic, mode_choice, True, "user")
    return detected
