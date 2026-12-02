"""R9 Chords Link end to end against a simulated FL Studio: patterns and
channels with their own scores, ilmcp running piano roll scripts in whichever
piano roll is open, and device.midiOutSysex capturing the replies."""

import json
import os
import sys
import types
import unittest

from support import A, C, F, G, bars, fake_flpianoroll

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
import build  # noqa: E402


class FakeFL(object):
    def __init__(self, channel_names=("Bass", "R9 Chords"), with_ilmcp=True):
        self.pattern_names = {1: "Bass"}
        self.current = 1
        self.channels = list(channel_names)
        self.selected = 0
        self.scores = {}
        self.sent = []
        self.stored = {}
        self.with_ilmcp = with_ilmcp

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

        general = types.ModuleType("general")
        general.getVersion = lambda: 40

        device = types.ModuleType("device")
        device.midiOutSysex = lambda data: fl.sent.append(bytes(data))

        patterns = types.ModuleType("patterns")
        patterns.patternNumber = lambda: fl.current
        patterns.patternCount = lambda: max(fl.pattern_names)
        patterns.getPatternName = lambda i: fl.pattern_names.get(i, "Pattern %d" % i)
        patterns.setPatternName = lambda i, name: fl.pattern_names.__setitem__(i, name)
        patterns.jumpToPattern = lambda i: setattr(fl, "current", i)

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
        channels.setChannelName = lambda i, name: fl.channels.__setitem__(i, name)

        ui = types.ModuleType("ui")
        ui.showWindow = lambda wid: None
        ui.setFocused = lambda wid: None

        found = {"midi": midi, "general": general, "device": device, "patterns": patterns,
                 "channels": channels, "ui": ui}
        if self.with_ilmcp:
            ilmcp = types.ModuleType("ilmcp")
            ilmcp.storePRScript = lambda name, code, description="": fl.stored.__setitem__(name, code)

            def run(name):
                code = fl.stored[name]
                fake_flpianoroll.score = fl.score()
                sys.modules["flpianoroll"].score = fake_flpianoroll.score
                exec(compile(code, name, "exec"), {"__name__": "prscript"})

            ilmcp.runPRScript = run
            def add_channel(*args):
                fl.channels.append("Channel %d" % (len(fl.channels) + 1))

            ilmcp.addChannel = add_channel
            found["ilmcp"] = ilmcp
        return found


def load_link(fl):
    saved = {name: sys.modules.get(name) for name in ("midi", "general", "device", "patterns", "channels", "ui", "ilmcp")}
    sys.modules.pop("ilmcp", None)
    sys.modules.pop("r9link", None)
    sys.modules.update(fl.modules())
    namespace = {"__name__": "device_R9ChordsLink"}
    try:
        exec(compile(build.build_link(), "device_R9ChordsLink.py", "exec"), namespace)
    finally:
        for name, module in saved.items():
            if module is None:
                sys.modules.pop(name, None)
            else:
                sys.modules[name] = module
    # The script keeps the module objects it imported; keep them reachable.
    return namespace


class Event(object):
    def __init__(self, sysex):
        self.sysex = sysex
        self.handled = False


def sysex(kind, payload):
    return bytes([0xF0, 0x7D, ord("R"), ord("9"), kind]) + json.dumps(payload).encode("ascii") + bytes([0xF7])


def replies(fl, kind):
    out = []
    for data in fl.sent:
        if data[4] == kind:
            out.append(json.loads(data[5:-1].decode("ascii")))
    return out


def drive(link, fl, steps=20):
    for _ in range(steps):
        link["OnIdle"]()
        if link["STATE"]["job"] is None:
            return


class Link(unittest.TestCase):
    def setUp(self):
        self.fl = FakeFL()
        for pitch, time, length in bars(A - 12, F - 12, C, G - 12):
            note = fake_flpianoroll.Note()
            note.number, note.time, note.length = pitch, time, length
            self.fl.score(1, 0).addNote(note)
        self.link = load_link(self.fl)

    def run_request(self, options=None):
        self.link["OnSysEx"](Event(sysex(0x10, {"options": options or {"style": "Pop", "strict_key": True}})))
        drive(self.link, self.fl)
        return replies(self.fl, 0x11)[-1]

    def test_hello_reports_what_fl_can_do(self):
        self.link["OnSysEx"](Event(sysex(0x01, {})))
        caps = replies(self.fl, 0x02)[-1]
        self.assertTrue(caps["ilmcp"])
        self.assertTrue(caps["runPRScript"])
        self.assertIn("runPRScript", caps["functions"])

    def test_chords_land_in_the_next_pattern_on_the_chords_channel(self):
        reply = self.run_request()
        self.assertTrue(reply["ok"], reply)
        self.assertEqual(reply["pattern_name"], "Bass Chords")
        self.assertEqual(reply["chords"], ["Am", "F", "C", "G"])
        target = reply["pattern"]
        self.assertEqual(target, 2)
        chords = self.fl.score(target, 1)
        self.assertGreater(chords.noteCount, 0)
        self.assertEqual(self.fl.score(1, 0).noteCount, 4)  # bass untouched
        self.assertEqual((self.fl.current, self.fl.selected), (1, 0))  # back on the bass

    def test_running_again_overwrites_the_same_pattern(self):
        first = self.run_request()
        count = self.fl.score(first["pattern"], 1).noteCount
        second = self.run_request()
        self.assertEqual(second["pattern"], first["pattern"])
        self.assertEqual(self.fl.score(first["pattern"], 1).noteCount, count)
        self.assertEqual(sorted(self.fl.pattern_names), [1, 2])

    def test_creates_the_chords_channel_when_missing(self):
        self.fl.channels = ["Bass"]
        reply = self.run_request()
        self.assertTrue(reply["ok"], reply)
        self.assertEqual(self.fl.channels, ["Bass", "R9 Chords"])
        self.assertGreater(self.fl.score(reply["pattern"], 1).noteCount, 0)

    def test_header_lets_fl_pick_the_script_for_the_port(self):
        head = build.build_link().splitlines()[:3]
        self.assertEqual(head, ["# name=R9 Chords Link", "# url=https://github.com/DEVSKB666/R9-CLOUD",
                                "# supportedDevices=R9 Chords"])

    def test_missing_chords_channel_is_reported_when_it_cannot_be_made(self):
        fl = FakeFL(channel_names=("Bass",))
        for pitch, time, length in bars(A - 12, F - 12, C, G - 12):
            note = fake_flpianoroll.Note()
            note.number, note.time, note.length = pitch, time, length
            fl.score(1, 0).addNote(note)
        link = load_link(fl)
        link["ilmcp"].addChannel = lambda *args: (_ for _ in ()).throw(TypeError("no"))
        link["OnSysEx"](Event(sysex(0x10, {"options": {}})))
        drive(link, fl)
        reply = replies(fl, 0x11)[-1]
        self.assertFalse(reply["ok"])
        self.assertTrue(reply.get("needs_channel"))

    def test_refuses_to_run_on_the_chords_pattern(self):
        self.fl.pattern_names[1] = "Bass Chords"
        reply = self.run_request()
        self.assertFalse(reply["ok"])

    def test_without_ilmcp_says_so(self):
        fl = FakeFL(with_ilmcp=False)
        fl.score(1, 0).addNote(fake_flpianoroll.Note())
        link = load_link(fl)
        link["OnSysEx"](Event(sysex(0x10, {"options": {}})))
        drive(link, fl)
        reply = replies(fl, 0x11)[-1]
        self.assertFalse(reply["ok"])
        self.assertIn("ilmcp", reply["message"])

    def test_lock_to_key_and_walking_defaults_reach_the_engine(self):
        reply = self.run_request({"style": "R&B / Neo-Soul", "strict_key": True, "spice": 1.0, "rhythm": "Follow bass"})
        self.assertTrue(reply["ok"], reply)
        self.assertNotIn("7", "".join(c for c in reply["chords"] if c.startswith("E")))  # no out-of-key E7


if __name__ == "__main__":
    unittest.main()
