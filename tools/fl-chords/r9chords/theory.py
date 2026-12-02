"""Music theory primitives: pitch classes, scales, chord qualities, chord names.

Pure Python 3.8, standard library only: this code is bundled into one FL Studio
piano roll script, where third-party packages are not available.
Note numbers follow FL Studio: 60 = C5.
"""

SHARP_NAMES = ("C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B")
FLAT_NAMES = ("C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B")

# Scale degrees (semitones above the tonic), seven notes each.
SCALES = {
    "major": (0, 2, 4, 5, 7, 9, 11),
    "minor": (0, 2, 3, 5, 7, 8, 10),
    "dorian": (0, 2, 3, 5, 7, 9, 10),
    "mixolydian": (0, 2, 4, 5, 7, 9, 10),
    "phrygian": (0, 1, 3, 5, 7, 8, 10),
    "harmonic minor": (0, 2, 3, 5, 7, 8, 11),
    "lydian": (0, 2, 4, 6, 7, 9, 11),
}
MINOR_FAMILY = ("minor", "dorian", "phrygian", "harmonic minor")
# Semitones from the tonic to the relative major (decides # or b spelling).
RELATIVE_MAJOR = {"major": 0, "lydian": 7, "mixolydian": 5, "minor": 3, "harmonic minor": 3, "dorian": 10, "phrygian": 8}
FLAT_MAJORS = {1, 3, 5, 8, 10}  # Db Eb F Ab Bb (Gb is spelled F#)

# Chord qualities: intervals (pitch classes above the root), symbol suffix,
# and voicing priority (most essential tone first; the 5th and root go last).
QUALITIES = {
    "maj": ((0, 4, 7), "", (4, 0, 7)),
    "min": ((0, 3, 7), "m", (3, 0, 7)),
    "dim": ((0, 3, 6), "dim", (3, 6, 0)),
    "aug": ((0, 4, 8), "aug", (4, 8, 0)),
    "sus2": ((0, 2, 7), "sus2", (2, 0, 7)),
    "sus4": ((0, 5, 7), "sus4", (5, 0, 7)),
    "maj7": ((0, 4, 7, 11), "maj7", (4, 11, 0, 7)),
    "7": ((0, 4, 7, 10), "7", (4, 10, 0, 7)),
    "m7": ((0, 3, 7, 10), "m7", (3, 10, 0, 7)),
    "m7b5": ((0, 3, 6, 10), "m7b5", (3, 10, 6, 0)),
    "dim7": ((0, 3, 6, 9), "dim7", (3, 6, 9, 0)),
    "mmaj7": ((0, 3, 7, 11), "m(maj7)", (3, 11, 0, 7)),
    "7sus4": ((0, 5, 7, 10), "7sus4", (5, 10, 0, 7)),
    "6": ((0, 4, 7, 9), "6", (4, 9, 0, 7)),
    "m6": ((0, 3, 7, 9), "m6", (3, 9, 0, 7)),
    "add9": ((0, 4, 7, 2), "add9", (4, 2, 0, 7)),
    "madd9": ((0, 3, 7, 2), "madd9", (3, 2, 0, 7)),
    "maj9": ((0, 4, 7, 11, 2), "maj9", (4, 11, 2, 0, 7)),
    "9": ((0, 4, 7, 10, 2), "9", (4, 10, 2, 0, 7)),
    "m9": ((0, 3, 7, 10, 2), "m9", (3, 10, 2, 0, 7)),
    "m11": ((0, 3, 7, 10, 2, 5), "m11", (3, 10, 5, 2, 0, 7)),
}
MAJOR_LIKE = {"maj", "maj7", "7", "6", "add9", "maj9", "9", "aug"}
MINOR_LIKE = {"min", "m7", "m6", "madd9", "m9", "m11", "mmaj7", "dim", "m7b5", "dim7"}

TRIADS = ("maj", "min", "dim", "aug", "sus2", "sus4")
SEVENTHS = ("maj7", "7", "m7", "m7b5", "dim7", "mmaj7", "7sus4")
NINTHS = ("maj9", "9", "m9", "m11", "add9", "madd9", "maj7", "7", "m7", "m7b5", "dim7", "7sus4")


def clamp(value, low, high):
    return low if value < low else high if value > high else value


def scale_pcs(tonic, mode):
    return frozenset((tonic + step) % 12 for step in SCALES[mode])


def is_minor_family(mode):
    return mode in MINOR_FAMILY


def uses_flats(tonic, mode):
    major = (tonic + RELATIVE_MAJOR.get(mode, 0)) % 12
    return major in FLAT_MAJORS


def pc_name(pc, flats):
    return (FLAT_NAMES if flats else SHARP_NAMES)[pc % 12]


def chord_pcs(root, quality):
    return frozenset((root + i) % 12 for i in QUALITIES[quality][0])


def role(interval, quality):
    """What the bass note is to the chord: root, third, fifth, seventh or ext."""
    if interval not in QUALITIES[quality][0]:
        return None
    if interval == 0:
        return "root"
    if interval in (3, 4):
        return "third"
    if interval in (6, 7, 8):
        return "fifth"
    if interval in (9, 10, 11):
        return "seventh"
    return "ext"  # 2 (sus2/9th) or 5 (sus4/11th)


def _split_root(text):
    """('C#', rest) for a leading note name, else (None, text)."""
    if not text or text[0] not in "ABCDEFG":
        return None, text
    if len(text) > 1 and text[1] in "#b":
        return text[:2], text[2:]
    return text[:1], text[1:]


def is_chord_name(text):
    """True only for symbols this tool writes, e.g. "Am7", "F/A", "Bbmaj9"."""
    root, rest = _split_root(str(text or ""))
    if root is None:
        return False
    suffix, _, bass = rest.partition("/")
    if suffix not in {q[1] for q in QUALITIES.values()}:
        return False
    if bass:
        bass_root, tail = _split_root(bass)
        return bass_root is not None and tail == ""
    return "/" not in rest


class Chord(object):
    """A chord candidate. `source` says where it comes from: diatonic, borrowed,
    secondary (V7/x), sub (tritone substitute) or pass (passing diminished);
    `target` is the root it must resolve to (secondary, sub, pass)."""

    __slots__ = ("root", "quality", "source", "target", "penalty", "pcs", "key")

    def __init__(self, root, quality, source="diatonic", target=None, penalty=0.0):
        self.root = root % 12
        self.quality = quality
        self.source = source
        self.target = target
        self.penalty = penalty
        self.pcs = chord_pcs(self.root, quality)
        self.key = (self.root, quality)

    def name(self, bass_pc=None, flats=False):
        spell_flats = flats
        if self.source in ("borrowed", "sub"):
            spell_flats = True
        elif self.source == "pass":
            spell_flats = False
        text = pc_name(self.root, spell_flats) + QUALITIES[self.quality][1]
        if bass_pc is not None and bass_pc % 12 != self.root:
            text += "/" + pc_name(bass_pc, flats)
        return text

    def __repr__(self):
        return "Chord(%s)" % self.name()
