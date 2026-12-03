"""How the chords are played: where each chord hits and for how long.

Follow bass is the signature mode: the chords hit exactly when the bass hits,
so the two parts lock into one groove. Randomness (humanize) comes from a fixed
seed so FL's live preview shows the same result every time it re-runs.
"""

RHYTHMS = ("Sustain", "Follow bass", "Stabs", "Offbeat", "Pulse 1/8", "Arp", "Sam Cha")


class _Rng(object):
    def __init__(self, seed):
        self.state = (int(seed) * 2654435761 + 12345) % 2147483647 or 1

    def uniform(self):
        """-1 .. 1"""
        self.state = (self.state * 48271) % 2147483647
        return (self.state / 2147483647.0) * 2.0 - 1.0


class Event(object):
    __slots__ = ("pitch", "time", "length", "velocity", "hit")

    def __init__(self, pitch, time, length, velocity, hit):
        self.pitch = pitch
        self.time = int(time)
        self.length = max(1, int(length))
        self.velocity = velocity
        self.hit = hit  # notes of one chord attack share a hit id (FL group)

    def __repr__(self):
        return "Event(%d @%d +%d)" % (self.pitch, self.time, self.length)


def spans(segments):
    """(start, end) each chord sounds: from its first attack to the next chord's."""
    out = []
    for i, seg in enumerate(segments):
        start = seg.chord_start
        end = segments[i + 1].chord_start if i + 1 < len(segments) else seg.end
        out.append((start, max(end, start + 1)))
    return out


def _grid(start, end, step, offset=0.0):
    t = (int(start // step) * step) + offset
    while t < start - 1e-6:
        t += step
    times = []
    while t < end - 1e-6:
        times.append(int(round(t)))
        t += step
    return times


def hits_for(seg, span, rhythm, timing):
    """[(time, length)] attacks of one chord."""
    start, end = span
    beat = timing.beat
    if rhythm == "Follow bass":
        attacks = [(t, l) for t, l in seg.hits if start <= t < end] or [(start, end - start)]
        out = []
        for i, (t, l) in enumerate(attacks):
            nxt = attacks[i + 1][0] if i + 1 < len(attacks) else end
            out.append((t, max(min(l, nxt - t, end - t), timing.ppq / 8.0)))
        return out
    if rhythm == "Stabs":
        return [(t, beat * 0.5) for t in _grid(start, end, beat)]
    if rhythm == "Sam Cha":  # Thai dance: a short 1/16 stab on every "and"
        return [(t, beat * 0.25) for t in _grid(start, end, beat, beat / 2.0)]
    if rhythm == "Offbeat":
        return [(t, beat * 0.4) for t in _grid(start, end, beat, beat / 2.0)]
    if rhythm == "Pulse 1/8":
        return [(t, beat / 2.0 * 0.85) for t in _grid(start, end, beat / 2.0)]
    return [(start, end - start)]  # Sustain (Arp is handled separately)


def render(segments, chords, voicings, timing, rhythm="Sustain", velocity=0.78, humanize=0.2, seed=0):
    rng = _Rng(seed + 7919 * len(segments))
    events = []
    hit = 0
    chord_spans = spans(segments)
    # Sustain: one long chord while the chord (and its voicing) stays the same.
    if rhythm == "Sustain":
        merged = []
        for i, span in enumerate(chord_spans):
            if merged and chords[i].key == chords[merged[-1][0]].key and voicings[i] == voicings[merged[-1][0]]:
                merged[-1] = (merged[-1][0], (merged[-1][1][0], span[1]))
            else:
                merged.append((i, span))
    else:
        merged = list(enumerate(chord_spans))
    strum = timing.ppq / 48.0 * humanize if rhythm in ("Sustain", "Follow bass") else 0.0
    for i, span in merged:
        voicing = voicings[i]
        if rhythm == "Arp":
            step = timing.beat / 4.0
            for n, t in enumerate(_grid(span[0], span[1], step)):
                pitch = voicing[n % len(voicing)]
                vel = velocity + (0.05 if timing.metric(t) >= 0.6 else 0.0) + rng.uniform() * 0.12 * humanize
                events.append(Event(pitch, t, step * 0.95, max(0.05, min(1.0, vel)), hit))
                hit += 1
            continue
        for t, length in hits_for(segments[i], span, rhythm, timing):
            accent = 0.05 if timing.metric(t) >= 0.75 else 0.0
            for v, pitch in enumerate(voicing):
                offset = int(round(v * strum))
                vel = velocity + accent + rng.uniform() * 0.12 * humanize
                events.append(Event(pitch, t + offset, max(1, length - offset), max(0.05, min(1.0, vel)), hit))
            hit += 1
    return events
