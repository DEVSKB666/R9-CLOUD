"""R9 Chords to Next Pattern: the one-key piano roll script (no dialog).

Run it in the piano roll of the bass (from Tools > Scripts once, then FL's
"Run last script again" shortcut, or the R9-CLOUD shortcut that presses it).
It writes the chords for the bass with the settings saved by R9-CLOUD, leaves
only the chords selected, and drops a request file; FL's "R9 Chords Link" MIDI
script then cuts them and pastes them into the next pattern on the chords
instrument. Piano roll scripts and MIDI scripts run in separate Pythons in FL
Studio 2026, so the request goes through a file in ~/.r9cloud/fl-link.
"""

import json
import os
import time

import flpianoroll as flp

LINK_DIR = os.environ.get("R9_LINK_DIR") or os.path.join(os.path.expanduser("~"), ".r9cloud", "fl-link")
KNOWN_OPTIONS = ("style", "spice", "mood", "extensions", "variation", "strict_key", "key_root", "key_mode",
                 "change", "voicing", "rhythm", "voices", "register", "velocity", "humanize")
DEFAULT_OPTIONS = {"style": "EDM / Future Bass", "spice": 0.0, "strict_key": True, "rhythm": "Follow bass",
                   "change": "auto"}
CHORD_COLOR = 5
# R9-CLOUD writes the saved settings into this line whenever they change: piano
# roll scripts in FL Studio 2026 cannot write files (and may not read them).
R9_SETTINGS = None  # R9-CLOUD writes the saved settings here


def _r9_settings():
    if isinstance(R9_SETTINGS, dict):
        return R9_SETTINGS
    try:
        with open(os.path.join(LINK_DIR, "settings.json"), encoding="utf-8") as f:
            data = json.load(f)
        return data if isinstance(data, dict) else {}
    except Exception:
        return {}


def _r9_quick():
    score = flp.score
    settings = _r9_settings()
    options = dict(DEFAULT_OPTIONS)
    options.update({k: v for k, v in (settings.get("options") or {}).items() if k in KNOWN_OPTIONS})
    color = settings.get("color", CHORD_COLOR)
    color = color if isinstance(color, int) and 0 <= color < 16 else CHORD_COLOR

    notes = [score.getNote(i) for i in range(score.noteCount)]
    bass = [(n.number, n.time, n.length) for n in notes if n.color != color]
    if not bass:
        flp.Utils.ShowMessage("R9 Chords: open the piano roll of your bass first (no bass notes here).")
        return
    # Chords left over from an earlier run that never moved: replace them.
    for i in range(score.noteCount - 1, -1, -1):
        if score.getNote(i).color == color:
            score.deleteNote(i)
    result = run(bass, ppq=score.PPQ, tsnum=score.tsnum, tsden=score.tsden, options=Options(**options),
                 fl_root=getattr(score, "snap_root_note", None), fl_helper=getattr(score, "snap_scale_helper", None))
    for i in range(score.noteCount):
        score.getNote(i).selected = False
    for event in result.events:
        note = flp.Note()
        note.number = int(event.pitch)
        note.time = int(event.time)
        note.length = int(event.length)
        note.velocity = float(event.velocity)
        note.color = color
        note.selected = True
        score.addNote(note)
    # The Link MIDI script moves the selected chords when FL reports this change
    # (R9-CLOUD's shortcut tells it to expect one). Where file writes work, a
    # request file also lets FL's own "Run last script again" key do the move.
    request = {"token": time.time(), "chords": [n for _, n in result.names], "key": result.key_name(),
               "notes": len(result.events)}
    try:
        if not os.path.isdir(LINK_DIR):
            os.makedirs(LINK_DIR)
        temp = os.path.join(LINK_DIR, "request.tmp")
        with open(temp, "w", encoding="utf-8") as f:
            json.dump(request, f)
        os.replace(temp, os.path.join(LINK_DIR, "request.json"))
    except BaseException:
        pass


_r9_quick()
