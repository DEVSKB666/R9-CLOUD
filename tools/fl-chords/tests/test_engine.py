import random
import time
import unittest

from support import A, B, Bb, C, Cs, D, E, F, G, PPQ, bars, bass, per_segment

from r9chords.engine import Options, bass_from_chords, run, run_from_chords
from r9chords.harmonize import Settings, universe
from r9chords.key import Key
from r9chords.theory import chord_pcs, scale_pcs

POP_TRIADS = dict(style="Pop", extensions="triads", spice=0.0, voicing="Close", rhythm="Sustain")


class Progressions(unittest.TestCase):
    def test_root_position_cadence(self):
        result = run(bars(C, F, G, C), options=Options(**POP_TRIADS))
        self.assertEqual(per_segment(result), ["C", "F", "G", "C"])
        self.assertEqual((result.key.tonic, result.key.mode), (0, "major"))

    def test_minor_pop_loop(self):
        result = run(bars(A - 12, F - 12, C, G - 12), options=Options(**POP_TRIADS))
        self.assertEqual(per_segment(result), ["Am", "F", "C", "G"])

    def test_descending_line_gets_inversions(self):
        line = bass((C, 0, 2), (B - 12, 2, 2), (A - 12, 4, 2), (G - 12, 6, 2))
        result = run(line, options=Options(change="2beats", **POP_TRIADS))
        self.assertEqual(per_segment(result), ["C", "G/B", "Am", "G"])

    def test_walking_bass_passing_tones_share_one_chord_per_bar(self):
        walk = bass((C, 0, 1), (E, 1, 1), (G, 2, 1), (A, 3, 1), (F, 4, 1), (A, 5, 1), (C + 12, 6, 1), (A, 7, 1))
        result = run(walk, options=Options(**POP_TRIADS))
        self.assertEqual(per_segment(result), ["C", "F"])

    def test_pedal_point_lets_chords_move_above_a_held_bass(self):
        result = run(bass((C, 0, 16)), options=Options(style="EDM / Future Bass", change="bar", spice=0.3))
        self.assertEqual(len(result.segments), 4)
        self.assertFalse(result.segments[0].pedal)
        self.assertTrue(all(s.pedal for s in result.segments[1:]))
        for name, chord in zip(per_segment(result), result.chords):
            self.assertTrue(chord.root == 0 or name.endswith("/C"), name)
        self.assertGreater(len({c.key for c in result.chords}), 1)

    def test_fl_scale_is_respected(self):
        dorian = "0,1,0,1,0,0,1,0,1,0,1,0"  # D dorian = white keys, C-aligned, 0 = in scale
        result = run(bars(D, G, A, D), options=Options(**POP_TRIADS), fl_root=2, fl_helper=dorian)
        self.assertEqual((result.key.tonic, result.key.mode, result.key.source), (2, "dorian", "fl"))
        self.assertEqual(per_segment(result), ["Dm", "G", "Am", "Dm"])

    def test_flat_keys_are_spelled_with_flats(self):
        result = run(bars(F, Bb, C, F), options=Options(**POP_TRIADS))
        self.assertEqual(per_segment(result), ["F", "Bb", "C", "F"])

    def test_chromatic_bass_note_is_harmonised_when_spicy(self):
        result = run(bars(C, Cs, D, G), options=Options(style="Pop", extensions="triads", spice=0.8))
        self.assertIn(1, result.chords[1].pcs, per_segment(result))

    def test_no_colour_chords_at_zero_spice(self):
        result = run(bars(C, Cs, D, G), options=Options(**POP_TRIADS))
        self.assertTrue(all(c.source == "diatonic" for c in result.chords))

    def test_lock_to_key_never_leaves_the_scale(self):
        for line in (bars(C, Cs, D, G), bars(A - 12, F - 12, C, E), bars(F, Bb, C, F)):
            for spice in (0.0, 0.5, 1.0):
                result = run(line, options=Options(strict_key=True, spice=spice, style="R&B / Neo-Soul"))
                scale = scale_pcs(result.key.tonic, result.key.mode)
                for chord in result.chords:
                    self.assertTrue(chord.pcs <= scale, (per_segment(result), result.key))
                    self.assertEqual(chord.source, "diatonic")

    def test_spice_unlocks_secondary_dominants(self):
        key = Key(0, "major")
        low = {c.source for c in universe(key, Settings(spice=0.0))}
        high = {c.source for c in universe(key, Settings(spice=1.0))}
        self.assertNotIn("secondary", low)
        self.assertTrue({"secondary", "pass", "sub"} <= high)

    def test_anticipated_downbeat_belongs_to_the_next_chord(self):
        line = bass((F, 0, 3.5), (C, 3.5, 4.5))
        result = run(line, options=Options(**POP_TRIADS))
        self.assertEqual(per_segment(result), ["F", "C"])
        self.assertFalse(result.segments[1].pedal)
        self.assertEqual(result.names[1][0], int(3.5 * PPQ))

    def test_variations_differ(self):
        line = bars(A - 12, F - 12, C, G - 12, A - 12, F - 12, C, E)
        names = {tuple(per_segment(run(line, options=Options(variation=v)))) for v in range(4)}
        self.assertGreater(len(names), 1)


class Voicing(unittest.TestCase):
    def test_chords_stay_clear_of_the_bass(self):
        for style in ("Pop", "EDM / Future Bass", "R&B / Neo-Soul", "Lo-fi / Jazz"):
            result = run(bars(C, A - 12, F - 12, G - 12), options=Options(style=style))
            for seg, voicing in zip(result.segments, result.voicings):
                self.assertGreaterEqual(min(voicing), seg.anchor_pitch + 12, style)

    def test_smooth_voice_leading(self):
        result = run(bars(C, A - 12, F - 12, G - 12, E, A - 12, D, G - 12),
                     options=Options(style="Pop", voicing="Close", voices=4))
        for a, b in zip(result.voicings, result.voicings[1:]):
            moves = sum(abs(x - y) for x, y in zip(a, b)) / float(len(b))
            self.assertLessEqual(moves, 3.0, (a, b))

    def test_voice_count(self):
        for voices in (3, 4, 5, 6):
            result = run(bars(C, F, G, C), options=Options(voices=voices, voicing="Close"))
            self.assertTrue(all(len(v) == voices for v in result.voicings), voices)


class Behaviour(unittest.TestCase):
    def test_deterministic(self):
        line = bars(A - 12, F - 12, C, G - 12)
        first = [(e.pitch, e.time, e.length, e.velocity) for e in run(line).events]
        second = [(e.pitch, e.time, e.length, e.velocity) for e in run(line).events]
        self.assertEqual(first, second)

    def test_follow_bass_hits_with_the_bass(self):
        line = bass((A - 12, 0, 0.75), (A - 12, 1.5, 0.5), (A - 12, 2.5, 1.5), (F - 12, 4, 0.75), (F - 12, 5.5, 2.5))
        result = run(line, options=Options(rhythm="Follow bass"))
        attacks = {e.time for e in result.events}  # the lowest voice is never strummed late
        self.assertTrue({t for _, t, _ in line} <= attacks)

    def test_overlapping_notes_reduce_to_the_lowest_line(self):
        line = bars(C, F, G, C) + bass((C + 12, 0, 4), (E + 12, 0, 4), (A, 4, 4))
        result = run(line, options=Options(**POP_TRIADS))
        self.assertEqual(per_segment(result), ["C", "F", "G", "C"])

    def test_all_rhythms_and_voicings_render(self):
        line = bars(A - 12, F - 12, C, G - 12)
        for rhythm in ("Sustain", "Follow bass", "Stabs", "Offbeat", "Pulse 1/8", "Arp", "Sam Cha"):
            for voicing in ("Close", "Open", "Drop-2", "Wide", "Rootless"):
                result = run(line, options=Options(rhythm=rhythm, voicing=voicing))
                self.assertTrue(result.events, (rhythm, voicing))
                self.assertTrue(all(e.length > 0 and 0 < e.velocity <= 1 for e in result.events))

    def test_sam_cha_stabs_every_and_with_a_sixteenth(self):
        line = bars(A - 12, F - 12, C, G - 12)
        result = run(line, options=Options(rhythm="Sam Cha"))
        beat = 96
        starts = sorted({e.time for e in result.events})
        self.assertEqual(starts, [b * beat + beat // 2 for b in range(16)])
        self.assertTrue(all(e.length == beat // 4 for e in result.events))

    def test_basic_is_in_key_in_every_key(self):
        """Basic: only major and minor chords of the song's scale, every key,
        every note of the bass and also with chromatic bass notes."""
        rng = random.Random(7)
        for tonic in range(12):
            for mode, degrees in (("major", (0, 2, 4, 5, 7, 9, 11)), ("minor", (0, 2, 3, 5, 7, 8, 10))):
                scale = scale_pcs(tonic, mode)
                for trial in range(6):
                    steps = [rng.choice(degrees) for _ in range(8)]
                    if trial == 5:
                        steps[3] = (steps[3] + 1) % 12  # a note outside the key
                    line = bass(*[(36 + (tonic + st) % 12, i * 2, 2) for i, st in enumerate(steps)])
                    for given in (True, False):
                        kw = {"key_root": tonic, "key_mode": mode} if given else {}
                        result = run(line, options=Options(style="Basic", spice=1.0, extensions="9ths",
                                                           strict_key=False, **kw))
                        key = scale if given else scale_pcs(result.key.tonic, result.key.mode)
                        for chord in result.chords:
                            self.assertIn(chord.quality, ("maj", "min"), (tonic, mode, steps))
                            self.assertTrue(chord_pcs(chord.root, chord.quality) <= key, (tonic, mode, steps, chord.root))
                        self.assertTrue(all(e.pitch % 12 in key for e in result.events))
                        self.assertTrue(all(len(v) == 3 for v in result.voicings), "three notes per chord")
                        k = result.key
                        for seg, chord in zip(result.segments, result.chords):
                            pc = seg.anchor % 12
                            if pc in key:
                                self.assertIn(pc, chord_pcs(chord.root, chord.quality), (tonic, mode, steps))
                                # the key's own chord on the bass note when it is major or minor
                                third = (pc + 3) % 12 in key or (pc + 4) % 12 in key
                                if (pc + 7) % 12 in key and third:
                                    self.assertEqual(chord.root, pc, (tonic, mode, steps))
                                else:
                                    self.assertIn((chord.root - k.tonic) % 12, (0, 5, 7), (tonic, mode, steps))

    def test_basic_puts_the_chords_on_the_bass_notes(self):
        # Each chord is the key's chord on the bass note: B G D A in D major is Bm G D A.
        result = run(bars(B - 12, G - 12, D, A - 12), options=Options(style="Basic"))
        self.assertEqual(result.key_name(), "D major")
        self.assertEqual([n for _, n in result.names], ["Bm", "G", "D", "A"])
        result = run(bars(D, B - 12, G - 12, A - 12), options=Options(style="Basic"))
        self.assertEqual([n for _, n in result.names], ["D", "Bm", "G", "A"])
        result = run(bars(A - 12, G - 12, F - 12, E - 12), options=Options(style="Basic"))
        self.assertEqual([n for _, n in result.names], ["Am", "G", "F", "Em"])
        result = run(bars(C, F - 12, G - 12, C), options=Options(style="Basic"))
        self.assertEqual([n for _, n in result.names], ["C", "F", "G", "C"])

    def test_empty_input(self):
        result = run([])
        self.assertEqual(result.events, [])

    def test_speed_for_live_preview(self):
        rng = random.Random(7)
        roots = [A - 12, F - 12, C, G - 12, D, E]
        notes = []
        for bar in range(128):
            root = rng.choice(roots)
            for beat in range(4):
                notes.append((root + rng.choice((0, 0, 7, 12)), (bar * 4 + beat) * PPQ, PPQ))
        options = Options(style="R&B / Neo-Soul", spice=0.7, variation=3, change="2beats")
        started = time.perf_counter()
        result = run(notes, options=options)
        elapsed = time.perf_counter() - started
        self.assertEqual(len(notes), 512)
        self.assertTrue(result.events)
        # Typical patterns are 4-16 bars and take a few ms; this 128-bar worst case
        # stays well under a second even on a busy machine.
        self.assertLess(elapsed, 3.0, "%.3fs" % elapsed)
        print("\n  128 bars / 512 notes / 256 chord slots: %.0f ms" % (elapsed * 1000))

    def test_chords_from_a_song_are_voiced_and_played(self):
        bar = 4 * PPQ
        chords = [(0, bar, 9, "min", None), (bar, 2 * bar, 5, "maj", None),
                  (2 * bar, 3 * bar, None, None, None),  # no chord: a gap
                  (3 * bar, 4 * bar, 0, "maj", 7)]  # C/G
        result = run_from_chords(chords, ppq=PPQ, options=Options(style="Basic", rhythm="Sustain"))
        self.assertEqual([n for _, n in result.names], ["Am", "F", "C/G"])
        for (start, end, root, quality, _), voicing in zip([c for c in chords if c[2] is not None], result.voicings):
            self.assertTrue({p % 12 for p in voicing} <= chord_pcs(root, quality))
        self.assertFalse([e for e in result.events if 2 * bar <= e.time < 3 * bar])
        self.assertTrue(all(e.time + e.length <= 4 * bar for e in result.events))
        stabs = run_from_chords(chords[:1], ppq=PPQ, options=Options(style="Basic", rhythm="Sam Cha"))
        self.assertEqual(sorted({e.time for e in stabs.events}), [PPQ // 2 + k * PPQ for k in range(4)])

    def test_bass_from_chords_plays_the_bass_note_low(self):
        bar = 4 * PPQ
        notes = bass_from_chords([(0, bar + 10, 9, "min", None), (bar, 2 * bar, 0, "maj", 7), (2 * bar, 3 * bar, None, None, None)])
        self.assertEqual([(p, t, l) for p, t, l, _ in notes], [(33, 0, bar), (31, bar, bar)])
        self.assertTrue(all(28 <= p < 40 for p, *_ in notes))

    def test_scale_helper(self):
        self.assertEqual(scale_pcs(9, "minor"), scale_pcs(0, "major"))


if __name__ == "__main__":
    unittest.main()
