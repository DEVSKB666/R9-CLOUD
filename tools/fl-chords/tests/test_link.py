"""The one-key flow end to end against a simulated FL Studio:
"R9 Chords to Next Pattern" (piano roll script) writes the chords next to the
bass and drops a request file; "R9 Chords Link" (MIDI script) cuts them, moves
to "<bass> Chords" on the chords instrument and pastes them. Scores belong to
(pattern, channel) pairs, Cut/Paste act on the focused piano roll, and the two
scripts share nothing but the request file, as in FL Studio 2026."""

import json
import os
import sys
import tempfile
import types
import unittest

from support import A, C, F, G, bars, fake_flpianoroll

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
import build  # noqa: E402

CHORD_COLOR = 5


class FakeFL(object):
    def __init__(self, channel_names=("Bass", "Keys")):
        self.pattern_names = {1: "Bass"}
        self.current = 1
        self.channels = list(channel_names)
        self.selected = 0
        self.scores = {}
        self.sent = []
        self.clipboard = []

    def score(self, pattern=None, channel=None):
        key = (self.current if pattern is None else pattern, self.selected if channel is None else channel)
        if key not in self.scores:
            self.scores[key] = fake_flpianoroll.Score()
        return self.scores[key]

    def modules(self):
        fl = self
        midi = types.ModuleType("midi")
        midi.widPianoRoll = 3
        midi.FFNEP_DontPromptName = 2
        midi.FPT_Cut = 50
        midi.FPT_Paste = 52
        midi.HW_Dirty_Patterns = 1024

        general = types.ModuleType("general")
        general.getVersion = lambda: 44

        device = types.ModuleType("device")
        device.midiOutSysex = lambda data: fl.sent.append(bytes(data))

        def global_transport(command, value):
            score = fl.score()
            if command == 50:  # Cut: the selected notes of the focused piano roll
                fl.clipboard = [n.clone() for n in score.notes if n.selected]
                score.notes = [n for n in score.notes if not n.selected]
            elif command == 52:  # Paste where they were
                for n in fl.clipboard:
                    score.addNote(n.clone())

        transport = types.ModuleType("transport")
        transport.globalTransport = global_transport

        patterns = types.ModuleType("patterns")
        patterns.patternNumber = lambda: fl.current
        patterns.patternCount = lambda: max(fl.pattern_names)
        patterns.getPatternName = lambda i: fl.pattern_names.get(i, "Pattern %d" % i)
        patterns.setPatternName = lambda i, name: fl.pattern_names.__setitem__(i, name)
        patterns.jumpToPattern = lambda i: setattr(fl, "current", i)

        def clear(i):
            for key in list(fl.scores):
                if key[0] == i:
                    fl.scores[key].notes = []

        patterns.clearPattern = clear

        def find_empty(flags):
            i = fl.current + 1
            while i in fl.pattern_names:
                i += 1
            fl.pattern_names[i] = "Pattern %d" % i
            fl.current = i

        patterns.findFirstNextEmptyPat = find_empty

        channels = types.ModuleType("channels")
        channels.channelCount = lambda: len(fl.channels)
        channels.getChannelName = lambda i: fl.channels[i]
        channels.selectedChannel = lambda: fl.selected
        channels.selectOneChannel = lambda i: setattr(fl, "selected", i)

        ui = types.ModuleType("ui")
        ui.showWindow = lambda wid: None
        ui.setFocused = lambda wid: None
        return {"midi": midi, "general": general, "device": device, "transport": transport,
                "patterns": patterns, "channels": channels, "ui": ui}


def exec_with(modules, source, name):
    saved = {key: sys.modules.get(key) for key in modules}
    sys.modules.update(modules)
    namespace = {"__name__": name}
    try:
        exec(compile(source, name, "exec"), namespace)
    finally:
        for key, module in saved.items():
            if module is None:
                sys.modules.pop(key, None)
            else:
                sys.modules[key] = module
    return namespace


class Event(object):
    def __init__(self, sysex):
        self.sysex = sysex
        self.handled = False


def replies(fl, kind):
    return [json.loads(d[5:-1].decode("ascii")) for d in fl.sent if d[4] == kind]


class OneKey(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        os.environ["R9_LINK_DIR"] = self.tmp.name
        self.fl = FakeFL()
        self.put_bass(self.fl)
        self.link = exec_with(self.fl.modules(), build.build_link(), "device_R9ChordsLink")

    def tearDown(self):
        os.environ.pop("R9_LINK_DIR", None)
        self.tmp.cleanup()

    @staticmethod
    def put_bass(fl):
        for pitch, time, length in bars(A - 12, F - 12, C, G - 12):
            note = fake_flpianoroll.Note()
            note.number, note.time, note.length = pitch, time, length
            fl.score(1, 0).addNote(note)

    def settings(self, **values):
        with open(os.path.join(self.tmp.name, "settings.json"), "w") as f:
            json.dump(values, f)

    def focus(self, **payload):
        body = json.dumps(payload).encode("ascii")
        self.link["OnSysEx"](Event(bytes([0xF0, 0x7D, ord("R"), ord("9"), 0x12]) + body + bytes([0xF7])))

    def press_key(self):
        """What the shortcut does: run the quick script in the bass piano roll,
        then let FL call the Link script's OnIdle a few times."""
        fake_flpianoroll.score = self.fl.score()
        sys.modules["flpianoroll"].score = fake_flpianoroll.score
        exec_with({}, build.build_quick(), "R9 Chords to Next Pattern")
        for _ in range(10):
            self.link["STATE"]["checked"] = 0
            self.link["OnIdle"]()
        return replies(self.fl, 0x11)[-1]

    def test_chords_move_into_the_next_pattern_on_the_chords_instrument(self):
        self.settings(options={"style": "Pop", "strict_key": True})
        reply = self.press_key()
        self.assertTrue(reply["ok"], reply)
        self.assertEqual((reply["pattern"], reply["pattern_name"], reply["channel"]), (2, "Bass Chords", "Keys"))
        self.assertEqual(reply["chords"], ["Am", "F", "C", "G"])
        chords = self.fl.score(2, 1)
        self.assertGreater(chords.noteCount, 0)
        self.assertTrue(all(n.color == CHORD_COLOR for n in chords.notes))
        self.assertEqual(self.fl.score(1, 0).noteCount, 4)  # only the bass is left in the bass pattern
        self.assertEqual((self.fl.current, self.fl.selected), (1, 0))  # back on the bass
        self.assertFalse(os.path.exists(os.path.join(self.tmp.name, "request.json")))

    def test_works_when_fl_blocks_file_writes(self):
        # FL Studio 2026 piano roll scripts cannot write files: the shortcut arms
        # the Link script and FL's pattern-change report triggers the move.
        os.environ["R9_LINK_DIR"] = os.path.join(self.tmp.name, "not-a-dir.txt")
        open(os.environ["R9_LINK_DIR"], "w").close()
        self.link["OnSysEx"](Event(bytes([0xF0, 0x7D, ord("R"), ord("9"), 0x12]) + b"{}" + bytes([0xF7])))
        fake_flpianoroll.score = self.fl.score()
        sys.modules["flpianoroll"].score = fake_flpianoroll.score
        exec_with({}, build.build_quick(), "R9 Chords to Next Pattern")
        self.link["OnRefresh"](0x20000)  # what FL 2026 on macOS reports for note edits
        self.link["STATE"]["changed"] -= 1
        for _ in range(10):
            self.link["OnIdle"]()
        reply = replies(self.fl, 0x11)[-1]
        self.assertTrue(reply["ok"], reply)
        self.assertGreater(self.fl.score(2, 1).noteCount, 0)
        self.assertEqual(self.fl.score(1, 0).noteCount, 4)

    def test_unarmed_pattern_changes_do_nothing(self):
        self.link["OnRefresh"](0x20000)
        for _ in range(5):
            self.link["OnIdle"]()
        self.assertEqual(replies(self.fl, 0x11), [])

    def test_settings_embedded_by_the_app_are_used(self):
        source = build.build_quick().replace(
            "R9_SETTINGS = None  # R9-CLOUD writes the saved settings here",
            "R9_SETTINGS = json.loads(r\'\'\'{\"options\": {\"style\": \"R&B / Neo-Soul\", \"strict_key\": true}}\'\'\')")
        self.assertIn("R9_SETTINGS = json.loads", source)
        fake_flpianoroll.score = self.fl.score()
        sys.modules["flpianoroll"].score = fake_flpianoroll.score
        exec_with({}, source, "R9 Chords to Next Pattern")
        for _ in range(10):
            self.link["STATE"]["checked"] = 0
            self.link["OnIdle"]()
        reply = replies(self.fl, 0x11)[-1]
        self.assertEqual(reply["chords"], ["Am9", "Fmaj9", "Cmaj9", "G9"])

    def test_each_press_makes_a_new_pattern_by_default(self):
        first = self.press_key()
        second = self.press_key()
        third = self.press_key()
        self.assertEqual([r["pattern_name"] for r in (first, second, third)],
                         ["Bass Chords", "Bass Chords 2", "Bass Chords 3"])
        self.assertEqual(len({r["pattern"] for r in (first, second, third)}), 3)
        for r in (first, second, third):
            self.assertGreater(self.fl.score(r["pattern"], 1).noteCount, 0)

    def test_chords_channel_and_mode_come_with_the_key_press(self):
        self.fl.channels = ["Bass", "Keys", "Serum"]
        self.focus(chord_channel="Serum", new_pattern=False)
        reply = self.press_key()
        self.assertEqual(reply["channel"], "Serum")

    def test_pressing_again_replaces_the_chords(self):
        self.focus(new_pattern=False)
        first = self.press_key()
        count = self.fl.score(first["pattern"], 1).noteCount
        second = self.press_key()
        self.assertEqual(second["pattern"], first["pattern"])
        self.assertEqual(self.fl.score(first["pattern"], 1).noteCount, count)
        self.assertEqual(sorted(self.fl.pattern_names), [1, 2])

    def test_the_instrument_picked_in_r9_is_used(self):
        self.fl.channels = ["Bass", "Kick", "Lead Pad", "Serum"]
        self.settings(chord_channel="Serum")
        reply = self.press_key()
        self.assertEqual(reply["channel"], "Serum")
        self.assertGreater(self.fl.score(reply["pattern"], 3).noteCount, 0)

    def test_a_chords_like_channel_is_found_without_settings(self):
        self.fl.channels = ["Bass", "Kick", "Warm Pad"]
        reply = self.press_key()
        self.assertEqual(reply["channel"], "Warm Pad")

    def test_refuses_on_the_chords_pattern(self):
        self.fl.pattern_names[1] = "Bass Chords"
        reply = self.press_key()
        self.assertFalse(reply["ok"])

    def test_needs_some_instrument_besides_the_bass(self):
        self.fl.channels = ["Bass"]
        reply = self.press_key()
        self.assertFalse(reply["ok"])
        self.assertTrue(reply.get("needs_channel"))

    def test_hello_lists_the_channels_for_the_app(self):
        self.link["OnSysEx"](Event(bytes([0xF0, 0x7D, ord("R"), ord("9"), 0x01]) + b"{}" + bytes([0xF7])))
        hello = replies(self.fl, 0x02)[-1]
        self.assertEqual(hello["mode"], "cut-paste")
        self.assertEqual(hello["channels"], ["Bass", "Keys"])

    def test_header_lets_fl_pick_the_script_for_the_port(self):
        head = build.build_link().splitlines()[:3]
        self.assertEqual(head, ["# name=R9 Chords Link", "# url=https://github.com/DEVSKB666/R9-CLOUD",
                                "# supportedDevices=R9 Chords"])

    def test_quick_script_has_no_dialog(self):
        source = build.build_quick()
        self.assertNotIn("def createDialog", source)
        self.assertNotIn("def apply(", source)


if __name__ == "__main__":
    unittest.main()
