"""A stand-in for FL Studio's `flpianoroll` module, following
"Piano roll script reference.txt" shipped with FL Studio 2026, so the real
createDialog()/apply() run in tests."""


class Note(object):
    def __init__(self):
        self.number = 60
        self.time = 0
        self.length = 96
        self.group = 0
        self.pan = 0.5
        self.velocity = 0.8
        self.release = 0.5
        self.color = 0
        self.fcut = 0.5
        self.fres = 0.5
        self.pitchofs = 0
        self.slide = False
        self.porta = False
        self.muted = False
        self.selected = False
        self.repeats = 0

    def clone(self):
        other = Note()
        other.__dict__.update(self.__dict__)
        return other


class Marker(object):
    def __init__(self):
        self.time = 0
        self.name = ""
        self.mode = 0
        self.tsnum = 4
        self.tsden = 4


class Score(object):
    def __init__(self, ppq=96, tsnum=4, tsden=4):
        self.PPQ = ppq
        self.tsnum = tsnum
        self.tsden = tsden
        self.notes = []
        self.markers = []
        self.snap_root_note = 0
        self.snap_scale_helper = "0,0,0,0,0,0,0,0,0,0,0,0"
        self._group = 1

    @property
    def noteCount(self):
        return len(self.notes)

    @property
    def markerCount(self):
        return len(self.markers)

    def addNote(self, note):
        self.notes.append(note)

    def getNote(self, index):
        return self.notes[index]

    def deleteNote(self, index):
        del self.notes[index]

    def clearNotes(self, all=False):
        self.notes = [] if all else [n for n in self.notes if not n.selected]

    def addMarker(self, marker):
        self.markers.append(marker)

    def getMarker(self, index):
        return self.markers[index]

    def deleteMarker(self, index):
        del self.markers[index]

    def getNextFreeGroupIndex(self):
        used = {n.group for n in self.notes}
        while self._group in used:
            self._group += 1
        return self._group


class ScriptDialog(object):
    def __init__(self, title, description):
        self.title = title
        self.description = description
        self.values = {}
        self.options = {}

    def AddInputKnob(self, name, value, min, max, hint=""):
        self.values[name] = float(value)

    def AddInputKnobInt(self, name, value, min, max, reserved=0, hint=""):
        # FL Studio 2026's real signature: the 5th argument is an int ("reserved"),
        # and passing a hint string there raises TypeError.
        if not isinstance(reserved, int):
            raise TypeError("'str' object cannot be interpreted as an integer")
        self.values[name] = int(value)

    def AddInputCombo(self, name, options, value, hint=""):
        self.options[name] = list(options)
        self.values[name] = int(value)

    def AddInputCheckbox(self, name, value, hint=""):
        self.values[name] = bool(value)

    def GetInputValue(self, name):
        return self.values[name]

    def setText(self, description):
        self.description = description


class _Utils(object):
    def ShowMessage(self, msg):
        pass

    def log(self, msg):
        pass


score = Score()
Utils = _Utils()


def reset(ppq=96, tsnum=4, tsden=4):
    global score
    score = Score(ppq, tsnum, tsden)
    import sys
    sys.modules["flpianoroll"].score = score
    return score
