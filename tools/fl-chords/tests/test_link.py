"""The one-key flow end to end against a simulated FL Studio 2026, with what
was measured in the real one: R9-CLOUD sends RUN; "R9 Chords Link" (MIDI
script) clones the bass pattern, clears the other channels there, and runs
"♫ R9 Chords to Next Pattern" (piano roll script) twice from the piano roll's
Tools menu (Up picks the last script, Enter runs it): on the bass channel it
swaps the bass for markers holding the chords, on the chords channel it writes
them. Scores belong to (pattern, channel) pairs, markers to patterns, the piano
roll follows the selected channel only when opened again, and FL's Cut/Paste do
nothing when a MIDI script sends them. The two scripts share nothing."""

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
        self.undo, self.undo_step, self.edit_flags = 5, 0, 0x20000 | 256
        self.pattern_names = {1: "Bass"}
        self.current = 1
        self.channels = list(channel_names)
        self.types = {}  # channel index -> FL channel type (default: plugin)
        self.selected = 0
        self.scores = {}
        self.markers = {}  # pattern -> markers, seen by every channel's piano roll
        self.roll_channel = 0  # the channel the piano roll shows
        self.roll_hidden = False
        self.roll_reopened = 0
        self.sent = []
        self.clipboard = []
        self.menu_open = False
        self.focused_form = 3
        self.link = None
        self.quick_source = build.build_quick()
        self.menu_items = 0  # how often the Tools menu opened
        self.menu_fails = 0  # presses that open no menu (the piano roll was not in front)
        self.clones = 0
        self.tempo = 140000  # as FL counts it: thousandths of a BPM

    def score(self, pattern=None, channel=None):
        key = (self.current if pattern is None else pattern, self.selected if channel is None else channel)
        if key not in self.scores:
            self.scores[key] = fake_flpianoroll.Score()
        self.scores[key].markers = self.markers.setdefault(key[0], [])
        return self.scores[key]

    def step_of(self, note):
        return note.time // 24  # 16th notes at PPQ 96

    def modules(self):
        fl = self
        midi = types.ModuleType("midi")
        midi.widPianoRoll = 3
        midi.FFNEP_DontPromptName = 2
        midi.FPT_Cut = 50
        midi.FPT_Paste = 52
        midi.FPT_ItemMenu = 91
        midi.HW_Dirty_Patterns = 1024

        midi.REC_Tempo = 0x10000 + 5
        midi.REC_GetValue = 0x2
        midi.REC_Control = 0x20000
        midi.REC_UpdateControl = 0x10000000
        general = types.ModuleType("general")
        general.getVersion = lambda: 44
        general.getChangedFlag = lambda: 1
        general.getUndoHistoryPos = general.getUndoHistoryCount = lambda: fl.undo
        fl.rec_events = []
        general.processRECEvent = lambda event, value, flags: fl.rec_events.append((event, value, flags))

        mixer = types.ModuleType("mixer")
        mixer.getCurrentTempo = lambda asInt=False: fl.tempo

        device = types.ModuleType("device")
        device.midiOutSysex = lambda data: fl.sent.append(bytes(data))

        def global_transport(command, value):
            # FPT_Cut / FPT_Paste do nothing in FL 2026's piano roll (measured).
            if command == 91 and fl.menu_fails:
                fl.menu_fails -= 1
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

        patterns.getPatternLength = lambda i: 16

        def clone(i):
            # The copy goes right after the pattern and becomes the current one.
            shift = lambda p: p + 1 if p > i else p
            fl.pattern_names = {shift(p): n for p, n in fl.pattern_names.items()}
            fl.scores = {(shift(p), c): sc for (p, c), sc in fl.scores.items()}
            fl.markers = {shift(p): m for p, m in fl.markers.items()}
            fl.pattern_names[i + 1] = "Pattern %d" % (i + 1)
            for (p, c), sc in list(fl.scores.items()):
                if p == i:
                    copy = fl.score(i + 1, c)
                    copy.notes = [n.clone() for n in sc.notes]
            fl.markers[i + 1] = [m for m in fl.markers.get(i, [])]
            fl.current = i + 1
            fl.clones += 1

        patterns.clonePattern = clone

        def first_empty(flags):
            fl.empty_flags = flags
            fl.current = max(fl.pattern_names) + 1
            fl.pattern_names[fl.current] = "Pattern %d" % fl.current

        patterns.findFirstNextEmptyPat = first_empty

        channels = types.ModuleType("channels")
        channels.channelCount = lambda: len(fl.channels)
        channels.getChannelName = lambda i: fl.channels[i]
        channels.getChannelType = lambda i: fl.types.get(i, 2)
        channels.selectedChannel = lambda: fl.selected
        channels.selectOneChannel = lambda i: setattr(fl, "selected", i)
        channels.getGridBit = lambda c, s: int(any(fl.step_of(n) == s for n in fl.score(fl.current, c).notes))

        def set_grid_bit(c, s, value):
            score = fl.score(fl.current, c)
            if not value:
                score.notes = [n for n in score.notes if fl.step_of(n) != s]

        channels.setGridBit = set_grid_bit

        ui = types.ModuleType("ui")
        def show(wid):
            if wid == 3 and fl.roll_hidden:  # opened again: it shows the selected channel
                fl.roll_hidden = False
                fl.roll_channel = fl.selected

        def hide(wid):
            if wid == 3:
                fl.roll_hidden = True
                fl.roll_reopened += 1

        ui.showWindow = show
        ui.hideWindow = hide
        ui.setFocused = lambda wid: setattr(fl, "focused_form", wid) if fl.focused_form != -1 else None
        ui.getFocusedFormID = lambda: fl.focused_form
        ui.getVisible = lambda form: 1
        ui.isInPopupMenu = lambda: fl.menu_open
        ui.getProgTitle = lambda: "ขึ้นใจ.flp - FL Studio 2025"
        ui.closeAllMenu = lambda: None  # leaves the Tools menu open in FL 2026 (measured)
        ui.escape = lambda: setattr(fl, "menu_open", False)
        ui.up = lambda: setattr(fl, "picked", "last")

        def enter():
            # Enter on the last Scripts item runs our piano roll script on the
            # focused piano roll; FL then reports the edit (HW_Dirty_Undo | LEDs).
            fl.menu_open = False
            assert getattr(fl, "picked", None) == "last"
            fl.picked = None
            fake_flpianoroll.score = fl.score(fl.current, fl.roll_channel)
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
            fl.undo += fl.undo_step
            fl.link["OnRefresh"](fl.edit_flags)
            if fl.link["STATE"]["changed"] is not None:
                fl.link["STATE"]["changed"] -= 1  # as if a moment passed

        ui.enter = enter
        return {"midi": midi, "general": general, "device": device, "transport": transport,
                "patterns": patterns, "channels": channels, "ui": ui, "mixer": mixer}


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
        self.embed()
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
        """What R9-CLOUD does: write its settings into the piano roll script,
        armed for a while by the key press."""
        settings.setdefault("armed_until", 4e9)
        self.fl.quick_source = build.build_quick().replace(
            "R9_SETTINGS = None  # R9-CLOUD writes the saved settings here",
            "R9_SETTINGS = json.loads(r\'\'\'%s\'\'\')" % json.dumps(settings))

    def press_key(self, **payload):
        """The R9-CLOUD shortcut: RUN over SysEx, then FL calls OnIdle."""
        payload.setdefault("menu_ok", True)
        body = json.dumps(payload).encode("ascii")
        self.link["OnSysEx"](Event(bytes([0xF0, 0x7D, ord("R"), ord("9"), 0x12]) + body + bytes([0xF7])))
        for _ in range(200):  # FL idles until the job is done (or gives up)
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
        self.assertEqual(self.fl.score(1, 0).noteCount, 4)  # the bass pattern is untouched
        self.assertEqual(self.fl.score(2, 0).noteCount, 0)  # no bass in the chords pattern
        self.assertEqual(self.fl.markers[2], [])  # the markers that carried the chords are gone
        self.assertEqual((self.fl.current, self.fl.selected, self.fl.roll_channel), (1, 0, 0))  # back on the bass
        self.assertEqual(self.fl.menu_items, 2)
        self.assertFalse(self.fl.menu_open)

    def test_fl_2025_reports_the_edit_only_in_its_undo_history(self):
        self.fl.undo_step, self.fl.edit_flags = 1, 256
        self.slow_clock()
        self.press_key()
        self.assertTrue(replies(self.fl, 0x11)[-1]["ok"], replies(self.fl, 0x11))

    def test_a_full_undo_history_still_ends(self):
        self.fl.undo_step, self.fl.edit_flags = 0, 256
        self.slow_clock()
        self.press_key()
        self.assertTrue(replies(self.fl, 0x11)[-1]["ok"], replies(self.fl, 0x11))

    def test_a_press_is_quick_and_reports_how_long_it_took(self):
        body = json.dumps({"menu_ok": True}).encode("ascii")
        self.link["OnSysEx"](Event(bytes([0xF0, 0x7D, ord("R"), ord("9"), 0x12]) + body + bytes([0xF7])))
        ticks = 0
        while not replies(self.fl, 0x11) and ticks < 40:
            self.link["OnIdle"]()
            ticks += 1
        reply = replies(self.fl, 0x11)[-1]
        self.assertTrue(reply["ok"], reply)
        self.assertLessEqual(ticks, 6)  # clone, pick, wait, pick, wait (+1)
        self.assertIsInstance(reply["elapsed_ms"], int)

    def slow_clock(self):
        """OnIdle every 0.1 s, as in FL."""
        clock = types.SimpleNamespace(now=1000.0)
        def tick():
            clock.now += 0.1
            return clock.now
        self.link["time"] = types.SimpleNamespace(time=tick, sleep=lambda s: None)

    def test_a_menu_that_did_not_open_is_tried_again(self):
        self.slow_clock()
        self.fl.menu_fails = 2
        reply = self.press_key()
        self.assertTrue(reply["ok"], reply)
        self.assertGreater(self.fl.score(2, 1).noteCount, 0)

    def test_gives_up_when_the_menu_never_opens(self):
        self.slow_clock()
        self.fl.menu_fails = 99
        reply = self.press_key()
        self.assertFalse(reply["ok"])
        self.assertIn("piano roll did not answer", reply["message"])
        self.assertEqual((self.fl.current, self.fl.selected), (1, 0))  # back on the bass

    def test_one_instrument_needs_no_piano_roll_switching(self):
        self.fl.channels = ["Bass"]
        reply = self.press_key()
        self.assertTrue(reply["ok"], reply)
        self.assertEqual(self.fl.roll_reopened, 1)  # only to make sure it shows the bass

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
        self.assertEqual(sorted(self.fl.pattern_names), [1])  # no pattern made
        self.assertEqual(self.fl.menu_items, 0)

    def test_refuses_when_another_script_sorts_after_ours(self):
        reply = self.press_key(menu_ok=False, menu_problem="\"zzz\" comes after it")
        self.assertFalse(reply["ok"])
        self.assertIn("zzz", reply["message"])
        self.assertEqual(self.fl.menu_items, 0)

    def test_a_second_press_while_busy_is_ignored(self):
        body = json.dumps({"menu_ok": True}).encode("ascii")
        for _ in range(2):
            self.link["OnSysEx"](Event(bytes([0xF0, 0x7D, ord("R"), ord("9"), 0x12]) + body + bytes([0xF7])))
        for _ in range(40):
            self.link["OnIdle"]()
        self.assertEqual(self.fl.clones, 1)
        self.assertEqual(len(replies(self.fl, 0x11)), 1)

    def test_each_press_makes_a_new_pattern_by_default(self):
        first = self.press_key()
        second = self.press_key()
        third = self.press_key()
        names = ["Bass Chords", "Bass Chords 2", "Bass Chords 3"]
        self.assertEqual([r["pattern_name"] for r in (first, second, third)], names)
        by_name = {n: p for p, n in self.fl.pattern_names.items()}
        for name in names:  # each new one goes right after the bass
            self.assertGreater(self.fl.score(by_name[name], 1).noteCount, 0, name)
            self.assertEqual(self.fl.score(by_name[name], 0).noteCount, 0, name)
        self.assertEqual(self.fl.score(1, 0).noteCount, 4)

    def test_chords_channel_comes_with_the_key_press(self):
        self.fl.channels = ["Bass", "Keys", "Serum"]
        reply = self.press_key(chord_channel="Serum")
        self.assertEqual(reply["channel"], "Serum")
        self.assertGreater(self.fl.score(reply["pattern"], 2).noteCount, 0)

    def test_other_instruments_in_the_bass_pattern_are_not_copied(self):
        drum = fake_flpianoroll.Note()
        drum.number, drum.time, drum.length = 36, 0, 24
        self.fl.channels = ["Bass", "Keys", "Kick"]
        self.fl.types = {2: 0}
        self.fl.score(1, 2).addNote(drum)
        reply = self.press_key()
        self.assertTrue(reply["ok"], reply)
        self.assertEqual(self.fl.score(2, 2).noteCount, 0)
        self.assertEqual(self.fl.score(1, 2).noteCount, 1)  # still in the bass pattern

    def test_running_the_script_by_hand_changes_nothing(self):
        self.embed(armed_until=0)
        score = self.fl.score(1, 0)
        sys.modules["flpianoroll"].score = fake_flpianoroll.score = score
        messages = []
        saved = fake_flpianoroll.Utils.ShowMessage
        fake_flpianoroll.Utils.ShowMessage = messages.append
        try:
            exec_with({}, self.fl.quick_source, "by hand")
        finally:
            fake_flpianoroll.Utils.ShowMessage = saved
        self.assertEqual(score.noteCount, 4)
        self.assertEqual(score.markerCount, 0)
        self.assertIn("shortcut", messages[0])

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
        chords = self.fl.score(reply["pattern"], 4).notes
        self.assertTrue(chords, "chords in the new pattern")
        self.assertTrue(all(n.color == CHORD_COLOR for n in chords))  # the bass itself is gone there

    def test_drum_samples_are_never_the_chords_instrument(self):
        self.fl.channels = ["Bass", "Kick", "Lead"]
        self.fl.types = {1: 0}
        reply = self.press_key()
        self.assertTrue(reply["ok"], reply)
        self.assertEqual(reply["channel"], "Lead")

    def test_a_song_clip_selected_is_never_where_chords_go(self):
        # A song dropped in the playlist: FL selects its audio clip channel,
        # which has no piano roll. The chords go on a plugin before it.
        self.fl.channels = ["Keys", "Kick", "Jillian Rossi - On My Own"]
        self.fl.types = {1: 0, 2: 4}
        self.fl.selected = 2
        reply = self.import_song(self.SONG, name="Song", bass=False)
        self.assertTrue(reply["ok"], reply)
        self.assertEqual(reply["channel"], "Keys")

    def test_only_a_song_clip_and_samples_asks_for_an_instrument(self):
        self.fl.channels = ["Kick", "Jillian Rossi - On My Own"]
        self.fl.types = {0: 0, 1: 4}
        self.fl.selected = 1
        reply = self.import_song(self.SONG, name="Song", bass=False)
        self.assertFalse(reply["ok"])
        self.assertTrue(reply.get("needs_channel"), reply)

    def import_song(self, chords, **payload):
        """R9-CLOUD's Put in FL: the chart's chords in the script, then IMPORT."""
        job = {"chords": chords, "bass": payload.get("bass", True)}
        job.update(payload.pop("played", {}))
        self.embed(options={"style": "Basic", "rhythm": "Sustain"}, **{"import": job})
        payload.setdefault("menu_ok", True)
        payload.setdefault("bass", True)
        body = json.dumps(payload).encode("ascii")
        self.link["OnSysEx"](Event(bytes([0xF0, 0x7D, ord("R"), ord("9"), 0x16]) + body + bytes([0xF7])))
        for _ in range(200):  # FL idles until the job is done (or gives up)
            self.link["OnIdle"]()
        return replies(self.fl, 0x11)[-1]

    SONG = [[0, 4, 9, "min", None], [4, 8, 5, "maj", None], [8, 12, 0, "maj", 7], [12, 16, 7, "maj", None]]

    def test_a_song_chart_goes_into_a_new_pattern_with_chords_and_bass(self):
        before = [(n.number, n.time) for n in self.fl.score(1, 0).notes]
        reply = self.import_song(self.SONG, name="My Song", tempo=128.0)
        self.assertTrue(reply["ok"], reply)
        self.assertEqual((reply["pattern"], reply["pattern_name"], reply["channel"], reply["bass_channel"]),
                         (2, "My Song Chords", "Keys", "Bass"))
        chords = self.fl.score(2, 1)
        bass = self.fl.score(2, 0)
        ppq = chords.PPQ
        starts = sorted({n.time // (ppq // 4) * (ppq // 4) for n in chords.notes})  # strum: a tick or two late
        self.assertEqual(starts, [0, 4 * ppq, 8 * ppq, 12 * ppq])
        self.assertEqual([(n.number % 12, n.time) for n in sorted(bass.notes, key=lambda n: n.time)],
                         [(9, 0), (5, 4 * ppq), (7, 8 * ppq), (7, 12 * ppq)])
        self.assertEqual(self.fl.markers.get(2), [])  # the hand-over marker is gone
        self.assertEqual([(n.number, n.time) for n in self.fl.score(1, 0).notes], before)  # untouched
        self.assertEqual(self.fl.rec_events[-1][:2], (0x10000 + 5, 128000))
        self.assertEqual(self.fl.current, 2)

    def test_a_song_chart_without_bass_writes_only_the_chords(self):
        reply = self.import_song(self.SONG, name="Song", bass=False)
        self.assertTrue(reply["ok"], reply)
        self.assertIsNone(reply["bass_channel"])
        self.assertTrue(self.fl.score(2, 1).notes)
        self.assertFalse(self.fl.score(2, 0).notes)
        self.assertEqual(self.fl.rec_events, [])  # no tempo asked

    def test_the_songs_own_notes_go_in_as_they_are(self):
        played = {"notes": [[0, 1.5, 64, 0.8], [0, 1.5, 67, 0.7], [2.25, 0.5, 72, 0.9]],
                  "bass_notes": [[0, 3.75, 33, 0.9]]}
        reply = self.import_song(self.SONG, name="Song", played=played)
        self.assertTrue(reply["ok"], reply)
        ppq = self.fl.score(2, 1).PPQ
        self.assertEqual(sorted((n.number, n.time, n.length) for n in self.fl.score(2, 1).notes),
                         [(64, 0, int(1.5 * ppq)), (67, 0, int(1.5 * ppq)), (72, int(2.25 * ppq), ppq // 2)])
        self.assertEqual([(n.number, n.time, n.length) for n in self.fl.score(2, 0).notes], [(33, 0, int(3.75 * ppq))])

    def test_trace_explains_the_last_press(self):
        self.press_key()
        self.link["OnSysEx"](Event(bytes([0xF0, 0x7D, ord("R"), ord("9"), 0x14]) + b"{}" + bytes([0xF7])))
        trace = replies(self.fl, 0x15)[-1]["trace"]
        self.assertTrue(any("tools menu" in line for line in trace), trace)
        self.assertTrue(any("FL changed" in line for line in trace), trace)

    def test_hello_lists_the_channels_for_the_app(self):
        self.fl.types[0] = 4  # "Bass" is an audio clip here
        self.link["OnSysEx"](Event(bytes([0xF0, 0x7D, ord("R"), ord("9"), 0x01]) + b"{}" + bytes([0xF7])))
        hello = replies(self.fl, 0x02)[-1]
        self.assertEqual(hello["mode"], "menu")
        self.assertEqual(hello["channels"], ["Bass", "Keys"])
        # the open project, for "chords from a song"
        self.assertEqual(hello["title"], "ขึ้นใจ.flp - FL Studio 2025")
        self.assertEqual(hello["changed"], 1)
        self.assertEqual(hello["clips"], ["Bass"])
        self.assertEqual(hello["tempo"], 140)

    def test_a_tempo_change_is_told_without_asking(self):
        told = lambda: [r["tempo"] for r in replies(self.fl, 0x17)]

        def idle():
            self.link["STATE"]["look"] = 0
            self.link["OnIdle"]()

        self.link["OnInit"]()
        idle()
        self.assertEqual(told(), [])  # the hello said it already
        self.fl.tempo = 98500
        idle()
        idle()
        self.assertEqual(told(), [98.5])  # once, however long it stays
        self.fl.tempo = 100000
        self.link["OnIdle"]()  # too soon to look again
        self.assertEqual(told(), [98.5])
        idle()
        self.assertEqual(told(), [98.5, 100])

    def test_header_lets_fl_pick_the_script_for_the_port(self):
        head = build.build_link().splitlines()[:3]
        self.assertEqual(head, ["# name=R9 Chords Link", "# url=https://github.com/DEVSKB666/R9-CLOUD",
                                "# supportedDevices=R9 Chords"])

    def test_quick_script_has_no_dialog_and_writes_no_files(self):
        source = build.build_quick()
        self.assertNotIn("def createDialog", source)
        self.assertNotIn("def apply(", source)
        self.assertNotIn("request.json", source)
        self.assertNotIn("FPT_Cut", build.build_link())  # FL ignores Cut/Paste from MIDI scripts


if __name__ == "__main__":
    unittest.main()
