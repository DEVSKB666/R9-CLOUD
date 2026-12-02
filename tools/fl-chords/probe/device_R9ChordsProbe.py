# name=R9 Chords Probe
# url=https://github.com/DEVSKB666/R9-CLOUD
"""R9 Chords Link: one-time probe. Read-only: it prints what FL Studio's
scripting allows, so the automatic bass -> chords link can use what works.

It never edits notes. The only script it asks FL to run prints a line.
Results appear in View > Script output (copy everything that starts with [R9]).
"""

import sys
import time

import general
import midi
import patterns

STARTED = time.time()
STATE = {"tested": False, "seen_pr": False, "refreshes": 0}

PROBE_PR_CODE = (
    "import sys\n"
    "import flpianoroll as flp\n"
    "link = sys.modules.get('r9link')\n"
    "print('[R9 PR-run] ran from the MIDI script; notes in this piano roll:', flp.score.noteCount,"
    " '| shared value:', getattr(link, 'from_device', None))\n"
    "if link is not None:\n"
    "    link.ran_from_device = True\n"
)


def log(*parts):
    print("[R9] " + " ".join(str(p) for p in parts))


def describe(name):
    try:
        module = __import__(name)
    except Exception as error:  # noqa: BLE001 - the probe reports everything
        log(name, "-> import FAILED:", repr(error))
        return None
    names = [n for n in dir(module) if not n.startswith("_")]
    log(name, "-> OK (%d):" % len(names), ", ".join(names))
    return module


def shared_link():
    link = sys.modules.get("r9link")
    if link is None:
        link = type(sys)("r9link")
        sys.modules["r9link"] = link
    return link


def try_call(label, fn, *args):
    try:
        result = fn(*args)
        log("  ", label, "-> returned", repr(result))
        return True
    except Exception as error:  # noqa: BLE001
        log("  ", label, "-> raised", type(error).__name__, str(error)[:200])
        return False


def test_ilmcp():
    ilmcp = describe("ilmcp")
    if ilmcp is None:
        return
    for name in dir(ilmcp):
        if name.startswith("_"):
            continue
        member = getattr(ilmcp, name)
        log("   ilmcp.%s:" % name, repr(getattr(member, "__doc__", None))[:300])
    run = getattr(ilmcp, "runPRScript", None)
    store = getattr(ilmcp, "storePRScript", None)
    if store is not None:
        log(" storePRScript attempts (writes a harmless script named 'R9 Probe Stored'):")
        stored = (try_call("storePRScript(name, code, description)", store, "R9 Probe Stored", PROBE_PR_CODE, "R9 probe")
                  or try_call("storePRScript(name, code)", store, "R9 Probe Stored", PROBE_PR_CODE))
        log(" stored:", stored)
    if run is not None:
        log(" runPRScript attempts (the script only prints a line):")
        for label, args in (
            ("runPRScript(name)", ("R9 Probe Stored",)),
            ("runPRScript(code)", (PROBE_PR_CODE,)),
            ("runPRScript(name, code)", ("R9 Probe Stored", PROBE_PR_CODE)),
            ("runPRScript(name, code, '')", ("R9 Probe Stored", PROBE_PR_CODE, "")),
        ):
            if try_call(label, run, *args):
                break


def OnInit():
    log("probe start | python", sys.version.split()[0], "| MIDI scripting API", general.getVersion(),
        "| sys.modules id", id(sys.modules))
    for name in ("patterns", "channels", "ui", "general", "plugins", "device"):
        describe(name)
    current = patterns.patternNumber()
    log("current pattern:", current, repr(patterns.getPatternName(current)), "| pattern count:", patterns.patternCount())
    shared_link().from_device = "hello from the MIDI script"
    log("set r9link.from_device; now run piano roll > Tools > Scripts > R9 > R9 Probe")


def OnIdle():
    # Wait until FL has finished starting before touching the piano roll.
    if not STATE["tested"] and time.time() - STARTED > 4:
        STATE["tested"] = True
        test_ilmcp()
        log("ilmcp tests done. Open a piano roll, edit a note, then run R9 Probe from Tools > Scripts > R9.")
    link = sys.modules.get("r9link")
    if link is not None and not STATE["seen_pr"] and getattr(link, "from_pr", None):
        STATE["seen_pr"] = True
        log("SHARED STATE WORKS: the MIDI script sees the piano roll script's value:", link.from_pr)


def OnRefresh(flags):
    if flags & midi.HW_Dirty_Patterns and STATE["refreshes"] < 12:
        STATE["refreshes"] += 1
        current = patterns.patternNumber()
        log("pattern changed (HW_Dirty_Patterns) -> pattern", current, repr(patterns.getPatternName(current)))


def OnMidiMsg(event):
    event.handled = False
