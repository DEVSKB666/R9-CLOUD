"""Choose the chords for a whole phrase at once.

Candidates per slot come from the key (diatonic), its parallel modes (borrowed),
and, as Spice goes up, secondary dominants, passing diminished chords and
tritone substitutes. Each candidate gets a local score for how it fits the bass
in that slot (the anchor as root > third > seventh > fifth; passing tones are
tolerated, strong non-chord tones are not), and every pair of neighbours gets a
transition score (functional flow T -> PD -> D -> T, root motion, the style's
favourite loops, secondary chords resolving). A k-best Viterbi search returns
the best whole-phrase progressions; Variation picks among them.
"""

import heapq

from .theory import (Chord, MAJOR_LIKE, MINOR_LIKE, NINTHS, SEVENTHS, TRIADS, chord_pcs,
                     is_minor_family, role, scale_pcs)
from .key import Key
from .styles import STYLE_NAMES, STYLES, bigrams

EXTENSIONS = ("auto", "triads", "7ths", "9ths")
NINTH_FAMILY = {"maj9", "9", "m9", "m11", "add9", "madd9"}
SEVENTH_FAMILY = {"maj7", "7", "m7", "m7b5", "dim7", "mmaj7", "7sus4"}

# Parallel modes to borrow from, with a base cost (scaled down by Spice).
BORROW = {
    "major": (("minor", 0.8), ("mixolydian", 0.6), ("dorian", 0.9)),
    "lydian": (("major", 0.4), ("minor", 0.9)),
    "mixolydian": (("major", 0.4), ("minor", 0.8)),
    "minor": (("harmonic minor", 0.3), ("dorian", 0.6), ("phrygian", 0.8), ("major", 0.9)),
    "harmonic minor": (("minor", 0.2), ("dorian", 0.6), ("major", 0.9)),
    "dorian": (("minor", 0.4), ("harmonic minor", 0.6), ("major", 0.9)),
    "phrygian": (("minor", 0.4), ("harmonic minor", 0.6)),
}

ROLE_BONUS = {"root": 2.0, "third": 1.1, "seventh": 0.6, "fifth": 0.5, "ext": 0.2}
# Over a held (pedal) bass the harmony may move freely above it.
PEDAL_BONUS = {"root": 0.8, "fifth": 0.6, "third": 0.4, "seventh": 0.3, "ext": 0.2}
ROOT_MOTION = {0: 0.0, 1: -0.1, 2: 0.25, 3: 0.2, 4: 0.1, 5: 0.6, 6: -0.3, 7: 0.2, 8: 0.15, 9: 0.2, 10: 0.25, 11: -0.1}
FLOW = {("T", "PD"): 0.3, ("PD", "D"): 0.4, ("D", "T"): 0.5, ("T", "D"): 0.1, ("PD", "T"): 0.1,
        ("PD", "PD"): 0.05, ("D", "PD"): -0.3}
MAJOR_FUNCTIONS = {0: "T", 9: "T", 4: "T", 3: "T", 5: "PD", 2: "PD", 8: "PD", 10: "PD", 1: "PD",
                   7: "D", 11: "D", 6: "D"}
MINOR_FUNCTIONS = {0: "T", 3: "T", 8: "PD", 5: "PD", 2: "PD", 1: "PD", 4: "PD", 9: "PD",
                   7: "D", 10: "D", 11: "D", 6: "D"}
CANDIDATES_PER_SLOT = 16
BASIC_DEGREES = (0, 5, 7)  # I, IV, V
BASIC_ROOT_BONUS = 0.75  # Basic: the bass note as the chord's root


class Settings(object):
    """Harmony settings (all plain values so tests can build them directly)."""

    def __init__(self, style=STYLE_NAMES[1], spice=0.25, mood=0.0, extensions="auto", variation=0, strict_key=False):
        self.style = style if style in STYLES else STYLE_NAMES[1]
        # Lock to key: only chords built from the song's scale (never out of key).
        self.strict_key = bool(strict_key)
        self.spice = max(0.0, min(1.0, float(spice)))
        self.mood = max(-1.0, min(1.0, float(mood)))
        self.extensions = extensions if extensions in EXTENSIONS else "auto"
        self.variation = max(0, int(variation))
        if STYLES[self.style].get("basic"):
            # Basic never leaves the key, whatever the other settings say.
            self.strict_key, self.spice, self.extensions = True, 0.0, "auto"


def allowed_qualities(settings):
    style = STYLES[settings.style]
    if settings.extensions == "triads":
        return TRIADS
    if settings.extensions == "7ths":
        return SEVENTHS
    if settings.extensions == "9ths":
        return NINTHS
    if style.get("basic"):
        return ("maj", "min")
    chosen = [q for q, bonus in style["quality"].items() if bonus > -0.45]
    # Keep a diminished option so the leading-tone degree is never empty.
    if "dim" not in chosen and "m7b5" not in chosen:
        chosen.append("m7b5" if any(q in SEVENTH_FAMILY for q in chosen) else "dim")
    return tuple(chosen)


def function_of(chord, key):
    if chord.source in ("secondary", "sub", "pass"):
        return "D"
    table = MINOR_FUNCTIONS if is_minor_family(key.mode) else MAJOR_FUNCTIONS
    return table[(chord.root - key.tonic) % 12]


def universe(key, settings):
    """Every chord the search may use in this key, with its colour penalty."""
    scale = scale_pcs(key.tonic, key.mode)
    qualities = allowed_qualities(settings)
    spice = settings.spice
    chords = {}

    def add(chord):
        known = chords.get(chord.key)
        if known is None or chord.penalty < known.penalty:
            chords[chord.key] = chord

    for root in sorted(scale):
        for q in qualities:
            if chord_pcs(root, q) <= scale:
                add(Chord(root, q, "diatonic"))
    if STYLES[settings.style].get("basic"):
        # The three main chords only: I, IV and V (every scale note is in one).
        main = [c for c in chords.values() if (c.root - key.tonic) % 12 in BASIC_DEGREES]
        return main or list(chords.values())
    if settings.strict_key:
        return list(chords.values())
    for mode, cost in BORROW.get(key.mode, ()):
        other = scale_pcs(key.tonic, mode)
        penalty = cost * (1.6 - 1.4 * spice)
        for root in sorted(other):
            for q in qualities:
                pcs = chord_pcs(root, q)
                if pcs <= other and not pcs <= scale:
                    add(Chord(root, q, "borrowed", penalty=penalty))
    targets = [r for r in sorted(scale) if r != key.tonic and
               (chord_pcs(r, "maj") <= scale or chord_pcs(r, "min") <= scale)]
    triads = settings.extensions == "triads"
    if spice >= 0.3:
        for r in targets:
            dom = Chord((r + 7) % 12, "maj" if triads else "7", "secondary", target=r,
                        penalty=1.8 * (1 - spice) + 0.3)
            if dom.key not in chords:
                chords[dom.key] = dom
    if spice >= 0.5:
        for r in targets:
            passing = Chord((r - 1) % 12, "dim" if triads else "dim7", "pass", target=r,
                            penalty=1.6 * (1 - spice) + 0.3)
            if passing.key not in chords:
                chords[passing.key] = passing
    if spice >= 0.65:
        for r in [key.tonic] + targets:
            sub = Chord((r + 1) % 12, "maj" if triads else "7", "sub", target=r,
                        penalty=2.0 * (1 - spice) + 0.4)
            if sub.key not in chords:
                chords[sub.key] = sub
    return list(chords.values())


def local_score(segment, chord, settings, key, last=False):
    style = STYLES[settings.style]
    r = role((segment.anchor - chord.root) % 12, chord.quality)
    if r is None:
        score = -0.2 if segment.pedal else -3.0
    else:
        score = (PEDAL_BONUS if segment.pedal else ROLE_BONUS)[r]
    total = segment.total or 1.0
    for pc, weight in segment.weights.items():
        if pc == segment.anchor:
            continue
        share = weight / total
        score += 0.4 * share if pc in chord.pcs else -1.2 * share
    score -= chord.penalty
    score += style["quality"].get(chord.quality, -0.6)
    if settings.extensions == "9ths" and chord.quality in NINTH_FAMILY:
        score += 0.4
    if chord.quality in MAJOR_LIKE:
        score += 0.25 * settings.mood
    elif chord.quality in MINOR_LIKE:
        score -= 0.25 * settings.mood
    if last and chord.target is not None:
        score -= 0.8  # nothing left to resolve to
    return score


class _Transitions(object):
    def __init__(self, key, settings):
        style = STYLES[settings.style]
        self.key = key
        self.retro = style["retro"]
        self.pairs = bigrams(style, is_minor_family(key.mode))
        self.memo = {}

    def __call__(self, a, b, pedal):
        memo_key = (a.key, a.source, b.key, b.source, pedal)
        cached = self.memo.get(memo_key)
        if cached is not None:
            return cached
        if a.key == b.key:
            score = -(1.0 if pedal else 0.25)
        else:
            key = self.key
            score = ROOT_MOTION[(b.root - a.root) % 12]
            fa, fb = function_of(a, key), function_of(b, key)
            flow = FLOW.get((fa, fb), 0.0)
            if (fa, fb) == ("D", "PD") and self.retro:
                flow = 0.0
            score += flow
            if a.target is not None:
                score += 1.0 if b.root == a.target else -1.0
            if ((a.root - key.tonic) % 12, (b.root - key.tonic) % 12) in self.pairs:
                score += 0.35
        self.memo[memo_key] = score
        return score


def basic_key(segments, key):
    """Basic: of a major key and its relative minor (the same notes), the one
    whose I, IV and V have the bass notes as roots most often (Bm G D A is
    vi IV I V in D major, not i of B minor). A key you set yourself stays."""
    if key.source in ("user", "fl") or key.mode not in ("major", "minor"):
        return key
    if key.mode == "major":
        other = Key((key.tonic + 9) % 12, "minor", key.confident, key.source)
    else:
        other = Key((key.tonic + 3) % 12, "major", key.confident, key.source)

    def fit(k):
        return sum(seg.end - seg.start for seg in segments if (seg.anchor - k.tonic) % 12 in BASIC_DEGREES)

    return other if fit(other) > fit(key) else key


def candidates(segments, key, settings):
    pool = universe(key, settings)
    out = []
    last = len(segments) - 1
    for i, seg in enumerate(segments):
        scored = []
        for chord in pool:
            score = local_score(seg, chord, settings, key, last=(i == last))
            if (i == 0 or i == last) and chord.root == key.tonic and chord.source == "diatonic":
                score += 0.2  # phrases like to start and end at home
            scored.append((score, chord))
        if STYLES[settings.style].get("basic"):
            # Basic: the bass note must be one of the chord's notes when it can be.
            holds = [x for x in scored if seg.anchor % 12 in chord_pcs(x[1].root, x[1].quality)]
            scored = holds or scored
            # and best on the chord's root (dance chords sit on the bass).
            scored = [(s + (BASIC_ROOT_BONUS if c.root == seg.anchor % 12 else 0.0), c) for s, c in scored]
        scored.sort(key=lambda x: (-x[0], x[1].root, x[1].quality))
        out.append(scored[:CANDIDATES_PER_SLOT])
    return out


def kbest(slots, segments, transition, k):
    """k best paths through `slots` (lists of (local score, chord)).
    Returns [(total score, [chord, ...]), ...] best first."""
    if not slots:
        return []
    # Entries are (score, -prev index, -prev rank): on equal scores the better
    # ranked candidate wins, so results never depend on tie order.
    history = [[[(local, 1, 1)] for local, _ in slots[0]]]
    for t in range(1, len(slots)):
        prev_slot, prev_beams = slots[t - 1], history[t - 1]
        pedal = segments[t].pedal
        beams = []
        for local, chord in slots[t]:
            options = []
            for i, (_, prev_chord) in enumerate(prev_slot):
                step = transition(prev_chord, chord, pedal) + local
                for rank, beam in enumerate(prev_beams[i]):
                    options.append((beam[0] + step, -i, -rank))
            beams.append(heapq.nlargest(k, options))
        history.append(beams)
    finals = []
    for j, beam in enumerate(history[-1]):
        for rank, entry in enumerate(beam):
            finals.append((entry[0], -j, -rank))
    finals = heapq.nlargest(k, finals)
    paths = []
    for score, j, rank in finals:
        j, rank = -j, -rank
        chords = []
        for t in range(len(slots) - 1, -1, -1):
            chords.append(slots[t][j][1])
            _, j, rank = history[t][j][rank]
            j, rank = -j, -rank
        chords.reverse()
        paths.append((score, chords))
    return paths


VARIATION_ROOT_COST = 0.3  # discourage the roots earlier variations used in a slot
VARIATION_CHORD_COST = 0.5  # and, more, the exact chords (colours change first)


def harmonize(segments, key, settings):
    """The chord for each segment.

    Variation 0 is the best progression. Variation n re-runs the search after
    discouraging, slot by slot, what variations 0..n-1 chose: the flexible slots
    get a genuinely different chord (often a new root, i.e. a reharmonisation),
    while slots the bass pins down keep their chord.
    """
    if not segments:
        return []
    slots = candidates(segments, key, settings)
    transition = _Transitions(key, settings)
    used_roots = [dict() for _ in slots]
    used_chords = [dict() for _ in slots]
    path = None
    for _ in range(settings.variation + 1):
        adjusted = []
        for t, slot in enumerate(slots):
            rescored = [(score - VARIATION_ROOT_COST * used_roots[t].get(c.root, 0)
                         - VARIATION_CHORD_COST * used_chords[t].get(c.key, 0), c) for score, c in slot]
            rescored.sort(key=lambda x: (-x[0], x[1].root, x[1].quality))
            adjusted.append(rescored)
        path = kbest(adjusted, segments, transition, 1)[0][1]
        for t, chord in enumerate(path):
            used_roots[t][chord.root] = used_roots[t].get(chord.root, 0) + 1
            used_chords[t][chord.key] = used_chords[t].get(chord.key, 0) + 1
    return path
