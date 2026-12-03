"""The whole pipeline, independent of FL Studio (so it can be tested anywhere)."""

from .harmonize import Settings, basic_key, harmonize
from .key import resolve
from .rhythm import RHYTHMS, render, spans
from .segment import CHANGE_MODES, Segment, Timing, reduce_bass, segment
from .styles import STYLES
from .theory import QUALITIES, SCALES, Chord, pc_name, uses_flats
from .voicing import VOICING_MODES, lead


class Options(object):
    """Everything the dialog controls. Plain values with sensible defaults."""

    def __init__(self, **kw):
        self.harmony = Settings(
            style=kw.get("style", "EDM / Future Bass"),
            spice=kw.get("spice", 0.25),
            mood=kw.get("mood", 0.0),
            extensions=kw.get("extensions", "auto"),
            variation=kw.get("variation", 0),
            strict_key=kw.get("strict_key", False),
        )
        self.key_root = kw.get("key_root")  # 0-11 or None (auto)
        self.key_mode = kw.get("key_mode") if kw.get("key_mode") in SCALES else None
        self.change = kw.get("change", "auto") if kw.get("change", "auto") in CHANGE_MODES else "auto"
        style = STYLES[self.harmony.style]
        voicing = kw.get("voicing")
        self.voicing = voicing if voicing in VOICING_MODES else style["voicing"]
        rhythm = kw.get("rhythm")
        self.rhythm = rhythm if rhythm in RHYTHMS else style["rhythm"]
        self.voices = max(3, min(6, int(kw.get("voices", 4))))
        if style.get("basic"):
            self.voices = 3  # Basic: plain three-note chords
        self.register = max(48, min(84, int(kw.get("register", 67))))
        self.velocity = max(0.05, min(1.0, float(kw.get("velocity", 0.78))))
        self.humanize = max(0.0, min(1.0, float(kw.get("humanize", 0.2))))


class Result(object):
    def __init__(self, key, segments, chords, voicings, events, names):
        self.key = key
        self.segments = segments
        self.chords = chords
        self.voicings = voicings
        self.events = events
        self.names = names  # [(time, chord symbol)] at each chord change

    def key_name(self):
        if self.key is None:
            return ""
        return "%s %s" % (pc_name(self.key.tonic, uses_flats(self.key.tonic, self.key.mode)), self.key.mode)

    def summary(self, limit=8):
        names = [n for _, n in self.names]
        text = " - ".join(names[:limit]) + (" ..." if len(names) > limit else "")
        return "Key: %s | %s" % (self.key_name(), text)


def run(raw_notes, ppq=96, tsnum=4, tsden=4, options=None, fl_root=None, fl_helper=None):
    """raw_notes: iterable of (pitch, time, length) in ticks."""
    options = options or Options()
    timing = Timing(ppq, tsnum, tsden)
    bass = reduce_bass(raw_notes)
    if not bass:
        return Result(None, [], [], [], [], [])
    key = resolve(bass, timing.beat, timing.metric, options.key_root, options.key_mode, fl_root, fl_helper)
    segments = segment(bass, timing, options.change)
    if STYLES[options.harmony.style].get("basic"):
        key = basic_key(segments, key)
    chords = harmonize(segments, key, options.harmony)
    voicings = lead(chords, segments, options.voices, options.voicing, options.register)
    events = render(segments, chords, voicings, timing, options.rhythm, options.velocity,
                    options.humanize, seed=options.harmony.variation)
    flats = uses_flats(key.tonic, key.mode)
    names = []
    for (start, _), seg, chord in zip(spans(segments), segments, chords):
        name = chord.name(seg.anchor, flats)
        if not names or names[-1][1] != name:
            names.append((start, name))
    return Result(key, segments, chords, voicings, events, names)


BASS_LOW = 28  # E1: the bass of a chord sits in E1..D#2


def run_from_chords(chords, ppq=96, tsnum=4, tsden=4, options=None):
    """Chords already known (from a song): [(start, end, root, quality, bass)]
    in ticks, root/bass as pitch classes (bass None: the root). Voices and
    plays them like run() does. No chord (root None) leaves a gap."""
    options = options or Options()
    timing = Timing(ppq, tsnum, tsden)
    segments, picked = [], []
    for start, end, root, quality, bass in sorted(chords, key=lambda c: c[0]):
        if root is None or end <= start or quality not in QUALITIES:
            continue
        seg = Segment(int(start), int(end))
        seg.anchor = (root if bass is None else bass) % 12
        seg.anchor_pitch = BASS_LOW + (seg.anchor - BASS_LOW) % 12
        seg.max_pitch = seg.anchor_pitch
        seg.hits = [(seg.start, seg.end - seg.start)]
        segments.append(seg)
        picked.append(Chord(root, quality))
    if not segments:
        return Result(None, [], [], [], [], [])
    # A gap (no chord) ends the chord before it: spans() runs to the next start.
    for seg, nxt in zip(segments, segments[1:]):
        seg.end = min(seg.end, nxt.start)
    voicings = lead(picked, segments, options.voices, options.voicing, options.register)
    events = []
    for i, seg in enumerate(segments):
        part = render([seg], [picked[i]], [voicings[i]], timing, options.rhythm, options.velocity,
                      options.humanize, seed=options.harmony.variation + i)
        events.extend(part)
    names = []
    for seg, chord in zip(segments, picked):
        name = chord.name(seg.anchor)
        if not names or names[-1][1] != name:
            names.append((seg.start, name))
    return Result(None, segments, picked, voicings, events, names)


def bass_from_chords(chords, velocity=0.85):
    """One bass note per chord, its bass (or root) in E1..D#2:
    [(pitch, start, length, velocity)] in the chords' ticks."""
    out = []
    for start, end, root, quality, bass in sorted(chords, key=lambda c: c[0]):
        if root is None or end <= start:
            continue
        pc = (root if bass is None else bass) % 12
        out.append((BASS_LOW + (pc - BASS_LOW) % 12, int(start), int(end - start), velocity))
    for i in range(len(out) - 1):  # no overlap with the next note
        pitch, start, length, vel = out[i]
        out[i] = (pitch, start, max(1, min(length, out[i + 1][1] - start)), vel)
    return out
