"""Voicings and voice leading.

For each chord, build playable voicings above the bass (an octave of air so the
low end stays clean), then pick one per chord with dynamic programming so the
voices move as little as possible between chords and the top note moves in
small steps, like a keyboard player would.
"""

from itertools import combinations_with_replacement

from .theory import QUALITIES

VOICING_MODES = ("Close", "Open", "Drop-2", "Wide", "Rootless")
KEEP_PER_CHORD = 16


# Extra cost for doubling a tone when there are more voices than chord tones.
DOUBLING_COST = {0: 0.0, 7: 0.05, 3: 0.25, 4: 0.25}


def tone_classes(chord, voices, bass_pc, rootless):
    """Distinct pitch classes for the upper voices, most essential first."""
    order = list(QUALITIES[chord.quality][2])
    if rootless and len(order) > 3 and 0 in order:
        order.remove(0)
    bass_interval = (bass_pc - chord.root) % 12
    if bass_interval != 0 and bass_interval in order and len(order) > 2:
        # The bass already plays this tone (inversion): lowest priority above it.
        order.remove(bass_interval)
        order.append(bass_interval)
    return [(chord.root + iv) % 12 for iv in order[:voices]]


def _doublings(chord, tones, voices):
    """Ways to fill the voices left over: [(pitch classes to double, cost)]."""
    missing = voices - len(tones)
    if missing <= 0:
        return [((), 0.0)]
    present = [(chord.root + iv) % 12 for iv in (0, 7, 3, 4) if (chord.root + iv) % 12 in tones]
    present = present or list(tones)
    options = []
    for combo in combinations_with_replacement(present, missing):
        cost = sum(DOUBLING_COST.get((pc - chord.root) % 12, 0.4) for pc in combo)
        options.append((combo, cost))
    return options


def _with_doubles(notes, pcs):
    """Every way to add the doubled pitch classes an octave from an existing copy."""
    shapes = {tuple(notes)}
    for pc in pcs:
        grown = set()
        for shape in shapes:
            for p in shape:
                if p % 12 == pc:
                    for q in (p + 12, p - 12):
                        if q not in shape:
                            grown.add(tuple(sorted(shape + (q,))))
        shapes = grown
    return shapes


def _close_stacks(pcs, low):
    base = sorted(set(pcs))
    out = []
    for r in range(len(base)):
        seq = base[r:] + base[:r]
        for shift in (0, 12):
            first = low + ((seq[0] - low) % 12) + shift
            notes = [first]
            for pc in seq[1:]:
                notes.append(notes[-1] + (((pc - notes[-1]) % 12) or 12))
            out.append(tuple(notes))
    return out


def _shapes(close, mode):
    if mode in ("Close", "Rootless"):
        yield close
        if mode == "Rootless" and len(close) >= 4:
            notes = list(close)
            notes[-2] -= 12
            yield tuple(sorted(notes))
    elif mode == "Open":
        if len(close) >= 3:
            notes = list(close)
            notes[1] += 12
            yield tuple(sorted(notes))
        yield close
    elif mode == "Drop-2":
        notes = list(close)
        if len(close) >= 4:
            notes[-2] -= 12
        elif len(close) >= 3:
            notes[1] += 12
        yield tuple(sorted(notes))
    elif mode == "Wide":
        notes = [p + 12 if i % 2 else p for i, p in enumerate(close)]
        yield tuple(sorted(notes))
        yield close


def _static_cost(notes, center):
    cost = abs(sum(notes) / float(len(notes)) - center) * 0.08
    for i in range(len(notes)):
        for j in range(i + 1, len(notes)):
            if notes[j] - notes[i] == 13:
                cost += 0.6  # minor ninth clash
    if len(notes) > 1 and notes[1] - notes[0] <= 2 and notes[0] < 60:
        cost += 0.4  # muddy cluster at the bottom
    return cost


def voicing_options(chord, voices, mode, bass_pc, low, center):
    rootless = mode == "Rootless"
    tones = tone_classes(chord, voices, bass_pc, rootless)
    doublings = _doublings(chord, tones, voices)
    high = center + (12 if mode in ("Close", "Rootless") else 19)
    found = {}
    fallback = {}
    for close in _close_stacks(tones, low):
        for shape in _shapes(close, mode):
            for pcs, cost in doublings:
                for full in _with_doubles(shape, pcs):
                    if len(full) != voices or len(set(full)) != voices:
                        continue
                    total = _static_cost(full, center) + cost
                    if full[0] < low or full[-1] > high:
                        if full[0] >= low and (full not in fallback or total < fallback[full]):
                            fallback[full] = total + 1.0
                        continue
                    if full not in found or total < found[full]:
                        found[full] = total
    found = found or fallback  # extreme register: ignore the ceiling
    ranked = sorted(found.items(), key=lambda kv: (kv[1], kv[0]))
    return ranked[:KEEP_PER_CHORD]


def _movement(a, b):
    if len(a) == len(b):
        return sum(abs(x - y) for x, y in zip(a, b)) / float(len(b))
    return sum(min(abs(x - y) for x in a) for y in b) / float(len(b))


def _top_line(a, b):
    d = abs(a[-1] - b[-1])
    if d == 0:
        return 0.0
    if d <= 2:
        return -0.15
    if d <= 4:
        return 0.1
    return 0.1 + 0.15 * (d - 4)


def lead(chords, segments, voices=4, mode="Close", center=67):
    """One voicing (tuple of note numbers, low to high) per chord."""
    if not chords:
        return []
    cache = {}
    options = []
    for chord, seg in zip(chords, segments):
        low = int(max(seg.max_pitch + 5, seg.anchor_pitch + 12, center - 9))
        cache_key = (chord.key, voices, mode, seg.anchor, low, center)
        if cache_key not in cache:
            cache[cache_key] = voicing_options(chord, voices, mode, seg.anchor, low, center)
        options.append(cache[cache_key])
    # Dynamic programming over (voicing per chord), minimising movement.
    costs = [cost for _, cost in options[0]]
    back = [[-1] * len(options[0])]
    for t in range(1, len(options)):
        prev, cur = options[t - 1], options[t]
        new_costs, pointers = [], []
        for shape, static in cur:
            best, arg = None, 0
            for i, (prev_shape, _) in enumerate(prev):
                c = costs[i] + _movement(prev_shape, shape) + _top_line(prev_shape, shape)
                if best is None or c < best:
                    best, arg = c, i
            new_costs.append(best + static)
            pointers.append(arg)
        costs = new_costs
        back.append(pointers)
    j = min(range(len(costs)), key=lambda i: (costs[i], i))
    result = []
    for t in range(len(options) - 1, -1, -1):
        result.append(options[t][j][0])
        j = back[t][j]
    result.reverse()
    return result
