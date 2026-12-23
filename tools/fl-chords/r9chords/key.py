"""Key detection for a bassline.

Order of trust: the user's explicit choice, then the scale set in FL Studio's
piano roll (snap to scale), then a bass model learned from real songs: how long
the bass stays on each note of a major or minor key, and which note it starts
on (POP909, 700 songs, MIT; tools/fl-chords/keymodel.py). On 209 other songs it
finds the right scale for 83% of 8-bar basslines, against 67% before.
"""

import math

from .theory import SCALES

# Share of bass time on each step above the tonic, and of the first bass note.
BASS_MAJOR = (0.2443, 0.0074, 0.0921, 0.0042, 0.0868, 0.1508, 0.0093, 0.2113, 0.0099, 0.1433, 0.0119, 0.0285)
BASS_MINOR = (0.3046, 0.0064, 0.0223, 0.103, 0.0047, 0.1173, 0.0032, 0.1496, 0.1192, 0.0106, 0.1527, 0.0065)
FIRST_MAJOR = (0.6996, 0.0049, 0.0077, 0.0049, 0.0207, 0.1265, 0.0049, 0.0439, 0.0049, 0.0723, 0.0049, 0.0049)
FIRST_MINOR = (0.6595, 0.0049, 0.0049, 0.1185, 0.0049, 0.0334, 0.0049, 0.0334, 0.1064, 0.0049, 0.0182, 0.0061)
PRIOR_MAJOR = 0.54
SHARPNESS = 30.0  # how much the bass histogram counts against the first note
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


def bass_histogram(notes, beat_ticks, metric):
    """12 pitch-class weights: duration in beats x metric weight of the onset."""
    hist = [0.0] * 12
    for note in notes:
        hist[note.pitch % 12] += (note.length / float(beat_ticks)) * (0.5 + metric(note.onset))
    return hist


def detect(notes, beat_ticks, metric):
    """The most likely major or minor key for this bass (log-likelihood under
    the learned bass profiles). confident: that key's notes get 90% or more of
    the probability (a major key and its relative minor share them)."""
    hist = bass_histogram(notes, beat_ticks, metric)
    total = sum(hist)
    if not notes or total <= 0:
        return Key(0, "major", confident=False)
    share = [h / total for h in hist]
    first = notes[0].pitch % 12
    scores = []
    for tonic in range(12):
        for mode, profile, start, prior in (("major", BASS_MAJOR, FIRST_MAJOR, PRIOR_MAJOR),
                                            ("minor", BASS_MINOR, FIRST_MINOR, 1.0 - PRIOR_MAJOR)):
            ll = SHARPNESS * sum(share[pc] * math.log(profile[(pc - tonic) % 12]) for pc in range(12))
            ll += math.log(start[(first - tonic) % 12]) + math.log(prior)
            scores.append((ll, tonic, mode))
    best = scores[0]
    for s in scores:
        if s[0] > best[0]:
            best = s
    weights = [math.exp(s[0] - best[0]) for s in scores]
    notes_of = lambda t, m: (t + (3 if m == "minor" else 0)) % 12
    same = sum(w for w, s in zip(weights, scores) if notes_of(s[1], s[2]) == notes_of(best[1], best[2]))
    return Key(best[1], best[2], same / sum(weights) >= 0.9)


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
    detected = detect(notes, beat_ticks, metric)
    hist = bass_histogram(notes, beat_ticks, metric)
    if root_choice is None and mode_choice is None:
        fl = from_fl_scale(fl_root, fl_helper)
        # FL's piano-roll scale wins only when the bass is itself ambiguous.
        # When the bass confidently spells a key, trust it: FL reports a scale
        # highlight even when the producer set none (its default, and on Windows
        # often not the song's key), which otherwise forced chords into the
        # wrong key, the relative major/minor of a confident reading included.
        if fl is not None and not detected.confident:
            return fl
    if root_choice is not None:
        # Tonic given: pick the mode the bass agrees with most.
        mode = max(("major", "minor"), key=lambda m: sum(hist[(root_choice + s) % 12] for s in SCALES[m]))
        return Key(root_choice, mode, True, "user")
    if mode_choice is not None:
        tonic = max(range(12), key=lambda t: (sum(hist[(t + s) % 12] for s in SCALES[mode_choice]) + 0.5 * hist[t], t == detected.tonic))
        return Key(tonic, mode_choice, True, "user")
    return detected
