"""FL Studio piano roll entry points: createDialog() and apply(form).

FL calls apply() again every time a control changes (live preview) after
restoring the original notes, so apply() must only depend on the notes it reads
and the form values. Only the dialog methods FL Studio's own factory scripts
use (AddInputKnob, AddInputKnobInt, AddInputCombo, AddInputCheckbox,
GetInputValue) are relied on.
"""

import flpianoroll as flp

from .engine import Options, run
from .rhythm import RHYTHMS
from .styles import DEFAULT_STYLE, STYLE_NAMES
from .theory import is_chord_name
from .voicing import VOICING_MODES

TITLE = "R9 Bass to Chords"
KEY_NAMES = ["Auto", "C", "C#/Db", "D", "D#/Eb", "E", "F", "F#/Gb", "G", "G#/Ab", "A", "A#/Bb", "B"]
SCALE_NAMES = ["Auto", "Major", "Minor", "Dorian", "Mixolydian", "Phrygian", "Harmonic minor", "Lydian"]
CHANGE_NAMES = ["Auto", "Every note", "Every beat", "Every 2 beats", "Every bar", "Every 2 bars"]
CHANGE_VALUES = ["auto", "note", "beat", "2beats", "bar", "2bars"]
EXTENSION_NAMES = ["Auto (style)", "Triads", "7ths", "9ths"]
EXTENSION_VALUES = ["auto", "triads", "7ths", "9ths"]
OUTPUT_NAMES = ["Add chords (chords selected)", "Replace bass with chords", "Add chords (all selected)"]
COLOR_NAMES = [str(i) for i in range(1, 17)]
DEFAULT_CHORD_COLOR = 5
DESCRIPTION = (
    "Chords from your bass, previewed live. Turn Style, Spice and Variation, then OK. "
    "The chords come out selected: Ctrl+X, open your pad or keys channel, Ctrl+V. "
    "Next time just press Ctrl+Alt+Y in the piano roll to run it again."
)


def _call(obj, names, *args):
    for name in names:
        method = getattr(obj, name, None)
        if method is not None:
            return method(*args)
    return None


def createDialog():
    form = flp.ScriptDialog(TITLE, DESCRIPTION)
    # Most used first: these five are all most people touch.
    form.AddInputCombo("Style", STYLE_NAMES, DEFAULT_STYLE,
                       "Pop, EDM, Trap, R&B, Lo-fi or House: favourite progressions and chord colours")
    form.AddInputCheckbox("Lock to key", True, "Only chords from the song's key: never out of key")
    form.AddInputKnob("Spice", 0.0, 0.0, 1.0, "Left: safe in-key chords. Right: borrowed, secondary and jazz chords (needs Lock to key off)")
    form.AddInputKnobInt("Variation", 0, 0, 9)
    # Default "walking" feel: chords hit with the bass and change with its main notes.
    form.AddInputCombo("Rhythm", ["Style default"] + list(RHYTHMS), 1 + list(RHYTHMS).index("Follow bass"),
                       "Follow bass = chords hit together with the bass")
    form.AddInputCombo("Output", OUTPUT_NAMES, 0, "Replace: use after pasting the bass into the chord instrument")
    # Fine tuning.
    form.AddInputKnob("Mood", 0.0, -1.0, 1.0, "Left: darker minor colours. Right: brighter major colours")
    form.AddInputCombo("Key", KEY_NAMES, 0, "Auto = the piano roll's scale if set, else detected from the bass")
    form.AddInputCombo("Scale", SCALE_NAMES, 0, "Auto = from FL's scale or detected")
    form.AddInputCombo("Chord change", CHANGE_NAMES, 0, "How often the chord may change (Auto follows the bass)")
    form.AddInputCombo("Voicing", ["Style default"] + list(VOICING_MODES), 0, "Close, Open, Drop-2, Wide (big EDM pads), Rootless (jazz/neo-soul)")
    form.AddInputCombo("Extensions", EXTENSION_NAMES, 0, "Triads, 7ths or 9ths (Auto = the style's taste)")
    form.AddInputKnobInt("Voices", 4, 3, 6)
    form.AddInputKnobInt("Register", 67, 52, 80)
    form.AddInputKnob("Velocity", 0.78, 0.05, 1.0, "How hard the chords are played")
    form.AddInputKnob("Humanize", 0.2, 0.0, 1.0, "Small velocity and strum variations (same every run)")
    form.AddInputCheckbox("Chord names", True, "Write chord symbols as piano roll markers")
    form.AddInputCombo("Chord color", COLOR_NAMES, DEFAULT_CHORD_COLOR, "Color group of the generated chords; notes in this color are replaced on the next run")
    return form


def _value(form, name, default):
    try:
        value = form.GetInputValue(name)
    except Exception:
        return default
    return default if value is None else value


def _index(form, name, size, default=0):
    try:
        i = int(round(float(_value(form, name, default))))
    except (TypeError, ValueError):
        return default
    return i if 0 <= i < size else default


def read_options(form):
    style = STYLE_NAMES[_index(form, "Style", len(STYLE_NAMES), DEFAULT_STYLE)]
    key = _index(form, "Key", len(KEY_NAMES))
    scale = _index(form, "Scale", len(SCALE_NAMES))
    voicing = _index(form, "Voicing", len(VOICING_MODES) + 1)
    rhythm = _index(form, "Rhythm", len(RHYTHMS) + 1, 1 + list(RHYTHMS).index("Follow bass"))
    return Options(
        style=style,
        key_root=None if key == 0 else key - 1,
        key_mode=None if scale == 0 else SCALE_NAMES[scale].lower(),
        change=CHANGE_VALUES[_index(form, "Chord change", len(CHANGE_VALUES))],
        spice=float(_value(form, "Spice", 0.0)),
        strict_key=bool(_value(form, "Lock to key", True)),
        mood=float(_value(form, "Mood", 0.0)),
        variation=_index(form, "Variation", 10),
        voicing=None if voicing == 0 else VOICING_MODES[voicing - 1],
        extensions=EXTENSION_VALUES[_index(form, "Extensions", len(EXTENSION_VALUES))],
        voices=_index(form, "Voices", 7, 4),
        register=_index(form, "Register", 128, 67),
        rhythm=None if rhythm == 0 else RHYTHMS[rhythm - 1],
        velocity=float(_value(form, "Velocity", 0.78)),
        humanize=float(_value(form, "Humanize", 0.2)),
    )


def _write_markers(score, names, first, last):
    """Chord symbols as markers; earlier chord markers in the range are replaced
    (user markers such as "Chorus" are never touched)."""
    for i in range(score.markerCount - 1, -1, -1):
        marker = score.getMarker(i)
        if first - 1 <= marker.time <= last and is_chord_name(marker.name):
            score.deleteMarker(i)
    for time, name in names:
        marker = flp.Marker()
        marker.time = int(time)
        marker.name = name
        score.addMarker(marker)


def apply(form):
    score = flp.score
    options = read_options(form)
    output = _index(form, "Output", len(OUTPUT_NAMES))
    color = _index(form, "Chord color", 16, DEFAULT_CHORD_COLOR)
    markers = bool(_value(form, "Chord names", True))

    notes = [score.getNote(i) for i in range(score.noteCount)]
    bass_notes = [(i, n) for i, n in enumerate(notes) if n.color != color]
    old_chords = [i for i, n in enumerate(notes) if n.color == color]
    if not bass_notes:
        _call(form, ("setText", "SetText"), "No bass notes found. Draw or select a bassline first.")
        return

    result = run([(n.number, n.time, n.length) for _, n in bass_notes],
                 ppq=score.PPQ, tsnum=getattr(score, "tsnum", 4), tsden=getattr(score, "tsden", 4),
                 options=options,
                 fl_root=getattr(score, "snap_root_note", None),
                 fl_helper=getattr(score, "snap_scale_helper", None))
    if not result.events:
        return

    first = min(n.time for _, n in bass_notes)
    last = max(n.time + n.length for _, n in bass_notes)

    # Remove what this run replaces (indices shift, so delete from the end).
    doomed = set(old_chords)
    if output == 1:
        doomed.update(i for i, _ in bass_notes)
    for i in sorted(doomed, reverse=True):
        score.deleteNote(i)
    if output != 1:
        for i in range(score.noteCount):
            score.getNote(i).selected = output == 2

    group_of = {}
    grouping = True
    for event in result.events:
        note = flp.Note()
        note.number = int(event.pitch)
        note.time = int(event.time)
        note.length = int(event.length)
        note.velocity = float(event.velocity)
        note.color = color
        note.selected = True
        if grouping and options.rhythm != "Arp":
            try:  # one group per chord attack: click one note, move the chord
                if event.hit not in group_of:
                    group_of[event.hit] = score.getNextFreeGroupIndex()
                note.group = group_of[event.hit]
            except Exception:
                grouping = False
        score.addNote(note)

    if markers:
        try:
            _write_markers(score, result.names, first, last)
        except Exception:
            pass  # markers are a bonus; the chords are already written

    _call(form, ("setText", "SetText"), result.summary())
