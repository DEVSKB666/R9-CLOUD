"""♫ R9 Chords to Next Pattern: the one-key piano roll script (no dialog).

FL's "R9 Chords Link" MIDI script runs it from the piano roll's Tools menu when
R9-CLOUD's shortcut is pressed (its name sorts last there), twice, in the new
pattern the Link script cloned from the bass pattern:
  1. on the bass channel ("pack"): reads the bass, works out the chords with
     the settings R9-CLOUD wrote into this file, removes the bass from the new
     pattern and leaves the chords in piano roll markers (markers belong to the
     pattern, so every channel's piano roll sees them),
  2. on the chords channel ("unpack"): writes the chords from the markers and
     removes the markers.
FL Studio 2026 gives piano roll scripts no other way out: they cannot write
files or keep anything between runs, and Cut/Paste cannot be driven from a MIDI
script. With no bass notes it shows a message and changes nothing. Run by hand
(not armed by R9-CLOUD) it explains to use the shortcut and changes nothing.
"""

import json
import os

import flpianoroll as flp

LINK_DIR = os.environ.get("R9_LINK_DIR") or os.path.join(os.path.expanduser("~"), ".r9cloud", "fl-link")
KNOWN_OPTIONS = ("style", "spice", "mood", "extensions", "variation", "strict_key", "key_root", "key_mode",
                 "change", "voicing", "rhythm", "voices", "register", "velocity", "humanize")
DEFAULT_OPTIONS = {"style": "EDM / Future Bass", "spice": 0.0, "strict_key": True, "rhythm": "Follow bass",
                   "change": "auto"}
CHORD_COLOR = 5
MARKER = "R9 chords "  # "R9 chords <part>/<total> <data>"
MARKER_CHUNK = 120  # characters of data per marker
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


def _r9_armed(settings):
    """R9-CLOUD arms the script for a short while when its shortcut is pressed."""
    try:
        import time
        return float(settings.get("armed_until") or 0) >= time.time()
    except Exception:
        return True  # no clock here: trust the Link script


def _r9_markers(score):
    """Our markers in this pattern: [(index, part, total, data)]."""
    found = []
    for i in range(score.markerCount):
        name = score.getMarker(i).name or ""
        if not name.startswith(MARKER):
            continue
        head, _, data = name[len(MARKER):].partition(" ")
        part, _, total = head.partition("/")
        try:
            found.append((i, int(part), int(total), data))
        except ValueError:
            pass
    return found


def _r9_encode(events):
    return ";".join("%d.%d.%d.%d" % (int(e.pitch), int(e.time), int(e.length), round(float(e.velocity) * 1000))
                    for e in events)


def _r9_decode(text):
    notes = []
    for item in text.split(";"):
        if item:
            pitch, time, length, velocity = (int(x) for x in item.split("."))
            notes.append((pitch, time, length, velocity / 1000.0))
    return notes


def _r9_pack(score, settings, color):
    """Bass channel of the new pattern: chords into markers, bass out."""
    if not _r9_armed(settings):
        flp.Utils.ShowMessage("R9 Chords: open your bass in the piano roll and press the R9-CLOUD shortcut "
                              "(this script is run by it).")
        return
    options = dict(DEFAULT_OPTIONS)
    options.update({k: v for k, v in (settings.get("options") or {}).items() if k in KNOWN_OPTIONS})
    bass = [(n.number, n.time, n.length) for n in (score.getNote(i) for i in range(score.noteCount))
            if n.color != color]
    if not bass:
        flp.Utils.ShowMessage("R9 Chords: open the piano roll of your bass first (no bass notes here).")
        return
    result = run(bass, ppq=score.PPQ, tsnum=score.tsnum, tsden=score.tsden, options=Options(**options),
                 fl_root=getattr(score, "snap_root_note", None), fl_helper=getattr(score, "snap_scale_helper", None))
    data = _r9_encode(result.events)
    chunks = [data[i:i + MARKER_CHUNK] for i in range(0, len(data), MARKER_CHUNK)] or [""]
    for i in range(score.noteCount - 1, -1, -1):
        score.deleteNote(i)
    for part, chunk in enumerate(chunks, 1):
        marker = flp.Marker()
        marker.time = 0
        marker.name = "%s%d/%d %s" % (MARKER, part, len(chunks), chunk)
        score.addMarker(marker)
    try:
        flp.Utils.log("R9 Chords: %s (%s)" % (" - ".join(n for _, n in result.names), result.key_name()))
    except Exception:
        pass


def _r9_unpack(score, found, color):
    """Chords channel of the new pattern: chords out of the markers."""
    parts = {part: data for _, part, _, data in found}
    total = found[0][2]
    for index, _, _, _ in sorted(found, reverse=True):
        score.deleteMarker(index)
    if sorted(parts) != list(range(1, total + 1)):
        flp.Utils.ShowMessage("R9 Chords: the chords did not arrive complete. Press the shortcut again.")
        return
    for i in range(score.noteCount - 1, -1, -1):
        if score.getNote(i).color == color:
            score.deleteNote(i)
    for pitch, time, length, velocity in _r9_decode("".join(parts[p] for p in sorted(parts))):
        note = flp.Note()
        note.number, note.time, note.length, note.velocity = pitch, time, length, velocity
        note.color = color
        score.addNote(note)


def _r9_quick():
    score = flp.score
    settings = _r9_settings()
    color = settings.get("color", CHORD_COLOR)
    color = color if isinstance(color, int) and 0 <= color < 16 else CHORD_COLOR
    found = _r9_markers(score)
    if found:
        _r9_unpack(score, found, color)
    else:
        _r9_pack(score, settings, color)


_r9_quick()
