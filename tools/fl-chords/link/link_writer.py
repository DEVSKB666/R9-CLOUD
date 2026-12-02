"""Piano roll side of R9 Chords Link (appended after the engine modules).

The Link MIDI script runs this in the piano roll of the "R9 Chords" channel in
the chords pattern. The bass and the settings come from the shared `r9link`
module the reader filled. The chords replace whatever this score held, so running
again overwrites instead of stacking. Work is done once per request even if FL
both executes the module and calls apply().
"""

import sys

import flpianoroll as flp


def _r9_link():
    return sys.modules.get("r9link")


def _r9_write():
    link = _r9_link()
    if link is None or getattr(link, "write_token", None) is None:
        return
    if getattr(link, "write_done", None) == link.write_token:
        return
    link.write_done = link.write_token
    try:
        score = flp.score
        options = dict(getattr(link, "options", {}) or {})
        known = ("style", "spice", "mood", "extensions", "variation", "strict_key", "key_root", "key_mode",
                 "change", "voicing", "rhythm", "voices", "register", "velocity", "humanize")
        options = {k: v for k, v in options.items() if k in known}
        ppq, tsnum, tsden = link.timing
        root, helper = link.scale
        result = run([(p, t, l) for p, t, l in link.bass], ppq=ppq, tsnum=tsnum, tsden=tsden,
                     options=Options(**options), fl_root=root, fl_helper=helper)
        for i in range(score.noteCount - 1, -1, -1):
            score.deleteNote(i)
        color = int(options.get("color", 5)) if isinstance(options.get("color", 5), int) else 5
        group_of = {}
        for event in result.events:
            note = flp.Note()
            note.number = int(event.pitch)
            note.time = int(event.time)
            note.length = int(event.length)
            note.velocity = float(event.velocity)
            note.color = color
            try:
                if event.hit not in group_of:
                    group_of[event.hit] = score.getNextFreeGroupIndex()
                note.group = group_of[event.hit]
            except Exception:
                pass
            score.addNote(note)
        try:
            for i in range(score.markerCount - 1, -1, -1):
                if is_chord_name(score.getMarker(i).name):
                    score.deleteMarker(i)
            for time, name in result.names:
                marker = flp.Marker()
                marker.time = int(time)
                marker.name = name
                score.addMarker(marker)
        except Exception:
            pass
        link.write_result = {"ok": True, "chords": [n for _, n in result.names], "key": result.key_name(),
                             "notes": len(result.events)}
    except Exception as error:  # reported back to the app
        link.write_result = {"ok": False, "message": "%s: %s" % (type(error).__name__, error)}


def createDialog():
    return flp.ScriptDialog("R9 Chords Link", "Writing chords from the bass pattern...")


def apply(form):
    _r9_write()


_r9_write()
