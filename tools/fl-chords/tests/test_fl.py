"""End to end through the real createDialog()/apply() with a fake flpianoroll,
and the same for the bundled .pyscript produced by build.py."""

import os
import sys
import tempfile
import unittest

from support import A, C, F, G, bars, fake_flpianoroll

from r9chords import fl_entry


def load_pattern(score, notes, color=0, selected=False):
    for pitch, time, length in notes:
        n = fake_flpianoroll.Note()
        n.number, n.time, n.length, n.color, n.selected = pitch, time, length, color, selected
        score.addNote(n)


class Dialog(unittest.TestCase):
    def setUp(self):
        self.score = fake_flpianoroll.reset()
        load_pattern(self.score, bars(A - 12, F - 12, C, G - 12))

    def chords(self):
        return [n for n in self.score.notes if n.color == fl_entry.DEFAULT_CHORD_COLOR]

    def test_defaults_add_selected_chords_and_markers(self):
        form = fl_entry.createDialog()
        fl_entry.apply(form)
        chords = self.chords()
        bass = [n for n in self.score.notes if n.color == 0]
        self.assertEqual(len(bass), 4)
        self.assertTrue(chords and all(n.selected for n in chords))
        self.assertFalse(any(n.selected for n in bass))
        self.assertTrue(self.score.markers)
        self.assertIn("Key:", form.description)

    def test_running_again_replaces_earlier_chords(self):
        form = fl_entry.createDialog()
        fl_entry.apply(form)
        count, markers = len(self.score.notes), len(self.score.markers)
        fl_entry.apply(form)
        self.assertEqual(len(self.score.notes), count)
        self.assertEqual(len(self.score.markers), markers)

    def test_user_markers_survive(self):
        marker = fake_flpianoroll.Marker()
        marker.name, marker.time = "Chorus", 0
        self.score.addMarker(marker)
        fl_entry.apply(fl_entry.createDialog())
        self.assertIn("Chorus", [m.name for m in self.score.markers])

    def test_replace_mode_leaves_only_chords(self):
        form = fl_entry.createDialog()
        form.values["Output"] = 1
        fl_entry.apply(form)
        self.assertTrue(self.score.notes)
        self.assertTrue(all(n.color == fl_entry.DEFAULT_CHORD_COLOR for n in self.score.notes))

    def test_every_option_runs(self):
        form = fl_entry.createDialog()
        for name, options in form.options.items():
            for index in range(len(options)):
                self.score = fake_flpianoroll.reset()
                load_pattern(self.score, bars(A - 12, F - 12, C, G - 12))
                form = fl_entry.createDialog()
                form.values[name] = index
                fl_entry.apply(form)
                self.assertTrue(self.score.notes, (name, index))

    def test_chords_are_written_even_if_markers_fail(self):
        original = fake_flpianoroll.Marker

        class Broken(object):
            def __init__(self):
                raise RuntimeError("no markers in this FL version")

        fake_flpianoroll.Marker = Broken
        try:
            fl_entry.apply(fl_entry.createDialog())
        finally:
            fake_flpianoroll.Marker = original
        self.assertTrue(self.chords())

    def test_empty_pattern_is_harmless(self):
        fake_flpianoroll.reset()
        form = fl_entry.createDialog()
        fl_entry.apply(form)
        self.assertIn("No bass notes", form.description)


class Bundle(unittest.TestCase):
    def test_app_embeds_the_current_script(self):
        sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
        import build
        with tempfile.TemporaryDirectory() as tmp:
            with open(build.build(os.path.join(tmp, "fresh.pyscript")), encoding="utf-8") as f:
                fresh = f.read()
        with open(build.APP_COPY, encoding="utf-8") as f:
            embedded = f.read()
        self.assertEqual(embedded, fresh, "run python3 tools/fl-chords/build.py to update the app's copy")
        with open(build.LINK_COPY, encoding="utf-8") as f:
            self.assertEqual(f.read(), build.build_link(), "run python3 tools/fl-chords/build.py to update the Link script")
        with open(build.QUICK_COPY, encoding="utf-8") as f:
            self.assertEqual(f.read(), build.build_quick(), "run python3 tools/fl-chords/build.py to update the quick script")

    def test_built_script_runs_in_fl_shape(self):
        sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
        import build
        with tempfile.TemporaryDirectory() as tmp:
            path = build.build(os.path.join(tmp, "R9 Bass to Chords.pyscript"))
            with open(path, encoding="utf-8") as f:
                source = f.read()
        self.assertNotIn("from .", source)
        self.assertNotIn("r9chords", source.split('"""', 2)[2].replace("r9chords package", ""))
        namespace = {"__name__": "pyscript"}
        exec(compile(source, "R9 Bass to Chords.pyscript", "exec"), namespace)
        score = fake_flpianoroll.reset()
        load_pattern(score, bars(C, F, G, C))
        form = namespace["createDialog"]()
        namespace["apply"](form)
        self.assertTrue(any(n.color == 5 for n in score.notes))


if __name__ == "__main__":
    unittest.main()
