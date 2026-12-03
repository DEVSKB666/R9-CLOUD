"""The one-key flow end to end against a simulated FL Studio 2026: R9-CLOUD
sends RUN; "R9 Chords Link" (MIDI script) opens the piano roll's Tools menu,
presses Up (the last script: ours) and Enter, which runs "♫ R9 Chords to Next
Pattern" (piano roll script): it writes the chords next to the bass, selected.
FL reports the edit; the Link script cuts them, moves to "<bass> Chords" on the
chords instrument and pastes them. Scores belong to (pattern, channel) pairs and
Cut/Paste act on the focused piano roll, as in FL. The two scripts share nothing."""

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
        self.types = {}  # channel index -> FL channel type (default: plugin)
        self.selected = 0
        self.scores = {}
        self.sent = []
        self.clipboard = []
        self.menu_open = False
        self.focused_form = 3
        self.link = None
        self.quick_source = build.build_quick()
        self.menu_items = 0  # how often the Tools menu opened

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
        midi.FPT_ItemMenu = 91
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
            elif command == 91:  # the focused piano roll's Tools menu
                fl.menu_open = True
                fl.menu_items += 1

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
        channels.getChannelType = lambda i: fl.types.get(i, 2)
        channels.selectedChannel = lambda: fl.selected
        channels.selectOneChannel = lambda i: setattr(fl, "selected", i)

        ui = types.ModuleType("ui")
        ui.showWindow = lambda wid: None
        ui.setFocused = lambda wid: setattr(fl, "focused_form", wid) if fl.focused_form != -1 else None
        ui.getFocusedFormID = lambda: fl.focused_form
        ui.isInPopupMenu = lambda: fl.menu_open
        ui.closeAllMenu = lambda: setattr(fl, "menu_open", False)
        ui.up = lambda: setattr(fl, "picked", "last")

        def enter():
            # Enter on the last Scripts item runs our piano roll script on the
            # focused piano roll; FL then reports the edit (HW_Dirty_Undo | LEDs).
            fl.menu_open = False
            assert getattr(fl, "picked", None) == "last"
            fl.picked = None
            fake_flpianoroll.score = fl.score()
            sys.modules["flpianoroll"].score = fake_flpianoroll.score
            messages = []
            saved = fake_flpianoroll.Utils.ShowMessage
            fake_flpianoroll.Utils.ShowMessage = lambda text: messages.append(text)
            try:
                exec_with({}, fl.quick_source, "R9 Chords to Next Pattern")
            finally:
                fake_flpianoroll.Utils.ShowMessage = saved
            if messages:
                fl.focused_form = -1  # FL's message box has the focus
            fl.link["OnRefresh"](0x20000 | 256)
            if fl.link["STATE"]["changed"] is not None:
                fl.link["STATE"]["changed"] -= 1  # as if a moment passed

        ui.enter = enter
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
        self.fl.link = self.link

    def tearDown(self):
        os.environ.pop("R9_LINK_DIR", None)
        self.tmp.cleanup()

    @staticmethod
    def put_bass(fl):
        for pitch, time, length in bars(A - 12, F - 12, C, G - 12):
            note = fake_flpianoroll.Note()
            note.number, note.time, note.length = pitch, time, length
            fl.score(1, 0).addNote(note)

    def embed(self, **settings):
        """What R9-CLOUD does: write its settings into the piano roll script."""
        self.fl.quick_source = build.build_quick().replace(
            "R9_SETTINGS = None  # R9-CLOUD writes the saved settings here",
            "R9_SETTINGS = json.loads(r\'\'\'%s\'\'\')" % json.dumps(settings))

    def press_key(self, **payload):
        """The R9-CLOUD shortcut: RUN over SysEx, then FL calls OnIdle."""
        payload.setdefault("menu_ok", True)
        body = json.dumps(payload).encode("ascii")
        self.link["OnSysEx"](Event(bytes([0xF0, 0x7D, ord("R"), ord("9"), 0x12]) + body + bytes([0xF7])))
        for _ in range(12):
            self.link["OnIdle"]()
        return replies(self.fl, 0x11)[-1]

    def test_chords_move_into_the_next_pattern_on_the_chords_instrument(self):
        self.embed(options={"style": "Pop", "strict_key": True})
        reply = self.press_key()
        self.assertTrue(reply["ok"], reply)
        self.assertEqual((reply["pattern"], reply["pattern_name"], reply["channel"]), (2, "Bass Chords", "Keys"))
        chords = self.fl.score(2, 1)
        self.assertGreater(chords.noteCount, 0)
        self.assertTrue(all(n.color == CHORD_COLOR for n in chords.notes))
        self.assertEqual(self.fl.score(1, 0).noteCount, 4)  # only the bass is left in the bass pattern
        self.assertEqual((self.fl.current, self.fl.selected), (1, 0))  # back on the bass
        self.assertEqual(self.fl.menu_items, 1)
        self.assertFalse(self.fl.menu_open)

    def test_settings_written_into_the_script_are_used(self):
        self.embed(options={"style": "R&B / Neo-Soul", "strict_key": True})
        reply = self.press_key()
        self.assertTrue(reply["ok"], reply)
        names = sorted({n.number for n in self.fl.score(2, 1).notes})
        self.embed(options={"style": "Pop", "strict_key": True})
        pop = self.press_key()
        self.assertNotEqual(names, sorted({n.number for n in self.fl.score(pop["pattern"], 1).notes}))

    def test_no_bass_moves_nothing(self):
        self.fl.scores[(1, 0)].notes = []
        reply = self.press_key()
        self.assertFalse(reply["ok"])
        self.assertTrue(reply.get("no_bass"))
        self.assertEqual(sorted(self.fl.pattern_names), [1])  # no pattern made, nothing cut

    def test_refuses_when_another_script_sorts_after_ours(self):
        reply = self.press_key(menu_ok=False, menu_problem="\"zzz\" comes after it")
        self.assertFalse(reply["ok"])
        self.assertIn("zzz", reply["message"])
        self.assertEqual(self.fl.menu_items, 0)

    def test_a_second_press_while_busy_is_ignored(self):
        body = json.dumps({"menu_ok": True}).encode("ascii")
        for _ in range(2):
            self.link["OnSysEx"](Event(bytes([0xF0, 0x7D, ord("R"), ord("9"), 0x12]) + body + bytes([0xF7])))
        for _ in range(12):
            self.link["OnIdle"]()
        self.assertEqual(self.fl.menu_items, 1)
        self.assertEqual(len(replies(self.fl, 0x11)), 1)

    def test_each_press_makes_a_new_pattern_by_default(self):
        first = self.press_key()
        second = self.press_key()
        third = self.press_key()
        self.assertEqual([r["pattern_name"] for r in (first, second, third)],
                         ["Bass Chords", "Bass Chords 2", "Bass Chords 3"])
        self.assertEqual(len({r["pattern"] for r in (first, second, third)}), 3)
        for r in (first, second, third):
            self.assertGreater(self.fl.score(r["pattern"], 1).noteCount, 0)
        self.assertEqual(self.fl.score(1, 0).noteCount, 4)

    def test_chords_channel_comes_with_the_key_press(self):
        self.fl.channels = ["Bass", "Keys", "Serum"]
        reply = self.press_key(chord_channel="Serum")
        self.assertEqual(reply["channel"], "Serum")
        self.assertGreater(self.fl.score(reply["pattern"], 2).noteCount, 0)

    def test_overwrite_mode_replaces_the_chords(self):
        first = self.press_key(new_pattern=False)
        count = self.fl.score(first["pattern"], 1).noteCount
        second = self.press_key(new_pattern=False)
        self.assertEqual(second["pattern"], first["pattern"])
        self.assertEqual(self.fl.score(first["pattern"], 1).noteCount, count)
        self.assertEqual(sorted(self.fl.pattern_names), [1, 2])

    def test_a_chords_like_channel_is_found_without_settings(self):
        self.fl.channels = ["Bass", "Kick", "Warm Pad"]
        reply = self.press_key()
        self.assertEqual(reply["channel"], "Warm Pad")

    def test_refuses_on_the_chords_pattern(self):
        self.fl.pattern_names[1] = "Bass Chords"
        reply = self.press_key()
        self.assertFalse(reply["ok"])
        self.assertEqual(self.fl.menu_items, 0)

    def test_a_project_with_only_drums_and_the_bass_uses_the_bass_instrument(self):
        # Like a new beat: four drum samples and the bass synth last.
        self.fl.channels = ["808 Kick", "808 Clap", "808 HiHat", "808 Snare", "808 Astronomic"]
        self.fl.types = {0: 0, 1: 0, 2: 0, 3: 0}
        self.fl.selected = 4
        for pitch, time, length in bars(A - 12, F - 12, C, G - 12):
            note = fake_flpianoroll.Note()
            note.number, note.time, note.length = pitch, time, length
            self.fl.score(1, 4).addNote(note)
        reply = self.press_key()
        self.assertTrue(reply["ok"], reply)
        self.assertEqual(reply["channel"], "808 Astronomic")
        self.assertEqual(reply["pattern_name"], "Bass Chords")
        self.assertTrue(self.fl.score(reply["pattern"], 4).notes, "chords pasted in the new pattern")

    def test_drum_samples_are_never_the_chords_instrument(self):
        self.fl.channels = ["Bass", "Kick", "Lead"]
        self.fl.types = {1: 0}
        reply = self.press_key()
        self.assertTrue(reply["ok"], reply)
        self.assertEqual(reply["channel"], "Lead")

    def test_trace_explains_the_last_press(self):
        self.press_key()
        self.link["OnSysEx"](Event(bytes([0xF0, 0x7D, ord("R"), ord("9"), 0x14]) + b"{}" + bytes([0xF7])))
        trace = replies(self.fl, 0x15)[-1]["trace"]
        self.assertTrue(any("tools menu" in line for line in trace), trace)
        self.assertTrue(any("FL changed" in line for line in trace), trace)

    def test_hello_lists_the_channels_for_the_app(self):
        self.link["OnSysEx"](Event(bytes([0xF0, 0x7D, ord("R"), ord("9"), 0x01]) + b"{}" + bytes([0xF7])))
        hello = replies(self.fl, 0x02)[-1]
        self.assertEqual(hello["mode"], "menu")
        self.assertEqual(hello["channels"], ["Bass", "Keys"])

    def test_header_lets_fl_pick_the_script_for_the_port(self):
        head = build.build_link().splitlines()[:3]
        self.assertEqual(head, ["# name=R9 Chords Link", "# url=https://github.com/DEVSKB666/R9-CLOUD",
                                "# supportedDevices=R9 Chords"])

    def test_quick_script_has_no_dialog_and_writes_no_files(self):
        source = build.build_quick()
        self.assertNotIn("def createDialog", source)
        self.assertNotIn("def apply(", source)
        self.assertNotIn("request.json", source)


if __name__ == "__main__":
    unittest.main()
