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
DEFAULT_OPTIONS = {"style": "Basic", "spice": 0.0, "strict_key": True, "rhythm": "Sam Cha",
                   "change": "auto"}
CHORD_COLOR = 5
MARKER = "R9 chords "  # "R9 chords <part>/<total> <data>"
MARKER_CHUNK = 120  # characters of data per marker
IMPORT_MARKER = "R9 bass next"  # chords from a song: the bass part comes next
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


def _r9_played(items, ppq):
    """The song's own notes, [(start, length, pitch, velocity)] in beats, in
    ticks. None when the import has none (the chords are voiced here)."""
    if not isinstance(items, list) or not items:
        return None
    out = []
    for item in items:
        try:
            start, length, pitch, velocity = item
            out.append((int(pitch), int(round(float(start) * ppq)), max(1, int(round(float(length) * ppq))),
                        max(0.05, min(1.0, float(velocity)))))
        except (TypeError, ValueError):
            continue
    return out or None


def _r9_import(score, settings, job, color):
    """Chords from a song (R9-CLOUD's chord chart): write one part, the chords
    or their bass, into this piano roll. Times arrive in beats."""
    options = dict(DEFAULT_OPTIONS)
    options.update({k: v for k, v in (settings.get("options") or {}).items() if k in KNOWN_OPTIONS})
    ppq = score.PPQ
    chords = []
    for item in job.get("chords") or []:
        try:
            start, end, root, quality, bass = item
            chords.append((int(round(float(start) * ppq)), int(round(float(end) * ppq)),
                           None if root is None else int(root), quality, None if bass is None else int(bass)))
        except (TypeError, ValueError):
            continue
    # The Link script runs this twice when the bass is wanted too: first on the
    # chords instrument (which leaves a marker), then on the bass instrument.
    bass_turn = [i for i in range(score.markerCount) if (score.getMarker(i).name or "") == IMPORT_MARKER]
    for i in sorted(bass_turn, reverse=True):
        score.deleteMarker(i)
    played = _r9_played(job.get("bass_notes" if bass_turn else "notes"), ppq)
    if played is not None:
        notes = played  # the notes the song plays, heard by R9-CLOUD's AI
    elif bass_turn:
        notes = bass_from_chords(chords)
    else:
        result = run_from_chords(chords, ppq=ppq, tsnum=score.tsnum, tsden=score.tsden, options=Options(**options))
        notes = [(e.pitch, e.time, e.length, e.velocity) for e in result.events]
    for i in range(score.noteCount - 1, -1, -1):
        score.deleteNote(i)
    for pitch, time, length, velocity in notes:
        note = flp.Note()
        note.number, note.time, note.length, note.velocity = int(pitch), int(time), int(length), float(velocity)
        note.color = color
        score.addNote(note)
    if job.get("bass") and not bass_turn:
        marker = flp.Marker()
        marker.time = 0
        marker.name = IMPORT_MARKER
        score.addMarker(marker)


def _r9_quick():
    score = flp.score
    settings = _r9_settings()
    color = settings.get("color", CHORD_COLOR)
    color = color if isinstance(color, int) and 0 <= color < 16 else CHORD_COLOR
    job = settings.get("import")
    if isinstance(job, dict):
        if _r9_armed(settings):
            _r9_import(score, settings, job, color)
        else:
            flp.Utils.ShowMessage("R9 Chords: use Put in FL on R9-CLOUD's chord chart (this script is run by it).")
        return
    found = _r9_markers(score)
    if found:
        _r9_unpack(score, found, color)
    else:
        _r9_pack(score, settings, color)


_r9_quick()
