"""From piano roll notes to harmonic segments.

1. reduce_bass: one monophonic bass line (the lowest note wins; notes stacked
   above a sounding bass note are ignored, so old chords never count as bass).
2. segment: split time into chord slots (harmonic rhythm), weigh the bass notes
   in each slot (longer and on stronger beats = structural; short notes on weak
   beats = passing tones) and find the anchor: the note the chord is built on.
   Anticipations (a bass note that starts up to half a beat before the slot and
   rings into it, very common in EDM/pop) belong to the slot they anticipate.
   A slot whose anchor is held over from before is a pedal: chords may move
   above it.
"""

CHANGE_MODES = ("auto", "note", "beat", "2beats", "bar", "2bars")


class Timing(object):
    __slots__ = ("ppq", "tsnum", "tsden", "beat", "bar")

    def __init__(self, ppq=96, tsnum=4, tsden=4):
        self.ppq = int(ppq) if ppq and ppq > 0 else 96
        self.tsnum = int(tsnum) if tsnum and tsnum > 0 else 4
        self.tsden = int(tsden) if tsden and tsden > 0 else 4
        # One bar = numerator x (4 / denominator) quarter notes (as in midiTimeline.ts).
        self.beat = self.ppq * 4.0 / self.tsden
        self.bar = self.beat * self.tsnum

    def metric(self, tick):
        """How strong a position is: downbeat 1.0 ... off the 16th grid 0.1."""
        pos = tick % self.bar
        beat = self.beat

        def on(step):
            return abs((pos / step) - round(pos / step)) < 1e-6

        if pos < 1e-6 or abs(pos - self.bar) < 1e-6:
            return 1.0
        if self.tsnum % 2 == 0 and on(self.bar / 2.0):
            return 0.75
        if on(beat):
            return 0.6
        if on(beat / 2.0):
            return 0.35
        if on(beat / 4.0):
            return 0.2
        return 0.1


class BassNote(object):
    __slots__ = ("pitch", "onset", "length", "eff")

    def __init__(self, pitch, onset, length):
        self.pitch = int(pitch)
        self.onset = int(onset)
        self.length = int(length)
        self.eff = self.onset  # onset used for segmentation (anticipations move)

    @property
    def end(self):
        return self.onset + self.length

    def __repr__(self):
        return "BassNote(%d @%d +%d)" % (self.pitch, self.onset, self.length)


def reduce_bass(raw):
    """raw: iterable of (pitch, time, length). Returns monophonic BassNotes."""
    notes = sorted(((int(p), int(t), int(l)) for p, t, l in raw if l > 0), key=lambda n: (n[1], n[0]))
    out = []
    for pitch, time, length in notes:
        if out:
            current = out[-1]
            if time == current.onset:
                continue  # same onset: the lower note (already kept) is the bass
            if time < current.end:
                if pitch > current.pitch:
                    continue  # stacked above the sounding bass note
                current.length = time - current.onset
        out.append(BassNote(pitch, time, length))
    return [n for n in out if n.length > 0]


class Segment(object):
    __slots__ = ("start", "end", "weights", "total", "anchor", "anchor_pitch", "max_pitch",
                 "pedal", "hits", "chord_start")

    def __init__(self, start, end):
        self.start = start
        self.end = end
        self.weights = {}
        self.total = 0.0
        self.anchor = 0
        self.anchor_pitch = 36
        self.max_pitch = 36
        self.pedal = False
        self.hits = []  # (time, length) of bass attacks in this slot
        self.chord_start = start

    def __repr__(self):
        return "Segment(%d-%d anchor=%d%s)" % (self.start, self.end, self.anchor, " pedal" if self.pedal else "")


def _dominant_share(notes, start, end):
    """(pitch class, share of sounding time) that dominates [start, end)."""
    weight = {}
    for n in notes:
        overlap = min(n.end, end) - max(n.onset, start)
        if overlap > 0:
            weight[n.pitch % 12] = weight.get(n.pitch % 12, 0) + overlap
    total = sum(weight.values())
    if not total:
        return None, 0.0
    pc = max(weight, key=lambda k: (weight[k], -k))
    return pc, weight[pc] / float(total)


def auto_length(notes, timing):
    """Half a bar when the bass clearly changes root mid-bar in most bars, else a bar."""
    if timing.tsnum % 2 or not notes:
        return timing.bar
    half = timing.bar / 2.0
    first_bar = int(notes[0].onset // timing.bar)
    last_bar = int((notes[-1].end - 1) // timing.bar)
    bars = changes = 0
    for b in range(first_bar, last_bar + 1):
        start = b * timing.bar
        a, share_a = _dominant_share(notes, start, start + half)
        c, share_c = _dominant_share(notes, start + half, start + timing.bar)
        if a is None and c is None:
            continue
        bars += 1
        if a is not None and c is not None and a != c and share_a >= 0.6 and share_c >= 0.6:
            changes += 1
    return half if bars and changes / float(bars) >= 0.5 else timing.bar


def _grid_length(mode, notes, timing):
    if mode == "beat":
        return timing.beat
    if mode == "2beats":
        return timing.beat * 2
    if mode == "bar":
        return timing.bar
    if mode == "2bars":
        return timing.bar * 2
    return auto_length(notes, timing)


def _mark_anticipations(notes, length, timing):
    for n in notes:
        n.eff = n.onset
        boundary = -(-n.onset // length) * length  # next slot boundary (ceil)
        lead = boundary - n.onset
        if 0 < lead <= timing.beat / 2.0 and n.end > boundary + timing.beat / 4.0:
            n.eff = int(boundary)


def _fill(seg, notes, timing):
    weights = {}
    anchor_notes = {}
    for n in notes:
        overlap = min(n.end, seg.end) - max(n.eff, seg.start)
        if overlap <= 0:
            continue
        held = n.eff < seg.start
        strength = 0.5 if held else timing.metric(n.eff)
        w = (overlap / timing.beat) * (0.5 + strength)
        if n.eff <= seg.start < n.end:
            w *= 1.5  # sounding when the chord starts
        pc = n.pitch % 12
        weights[pc] = weights.get(pc, 0.0) + w
        anchor_notes.setdefault(pc, []).append(n)
        if seg.start <= n.eff < seg.end:
            seg.hits.append((n.onset, n.length))
    if not weights:
        return False
    seg.weights = weights
    seg.total = sum(weights.values())
    seg.anchor = max(weights, key=lambda pc: (weights[pc], -pc))
    owners = anchor_notes[seg.anchor]
    seg.anchor_pitch = min(n.pitch for n in owners)
    seg.max_pitch = max(n.pitch for ns in anchor_notes.values() for n in ns)
    seg.pedal = all(n.eff < seg.start for n in owners)
    seg.hits.sort()
    seg.chord_start = min([seg.start] + [t for t, _ in seg.hits])
    return True


def segment(notes, timing, mode="auto"):
    if not notes:
        return []
    if mode == "note":
        for n in notes:
            n.eff = n.onset
        slots = []
        for i, n in enumerate(notes):
            end = notes[i + 1].onset if i + 1 < len(notes) else n.end
            slots.append((n.onset, max(end, n.onset + 1)))
    else:
        length = _grid_length(mode, notes, timing)
        _mark_anticipations(notes, length, timing)
        first = min(n.eff for n in notes)
        last = max(n.end for n in notes)
        start = (first // length) * length
        slots = []
        while start < last:
            slots.append((int(start), int(min(start + length, last))))
            start += length
    out = []
    for start, end in slots:
        seg = Segment(start, end)
        if _fill(seg, notes, timing):
            out.append(seg)
        elif out:
            out[-1].end = end  # silence: the previous chord rings on
    return out
