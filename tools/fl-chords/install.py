#!/usr/bin/env python3
"""Build the script and copy it into FL Studio's user piano roll scripts folder
(the "R9" sub folder becomes a category in Tools > Scripts).

macOS:   ~/Documents/Image-Line/FL Studio/Settings/Piano roll scripts/R9/
Windows: %USERPROFILE%/Documents/Image-Line/FL Studio/Settings/Piano roll scripts/R9/

Usage: python3 tools/fl-chords/install.py [target folder]
"""

import os
import shutil
import sys

import build


def default_folder():
    # Top level of the scripts menu: Tools > Scripts > R9 Bass to Chords (one click less).
    return os.path.join(os.path.expanduser("~"), "Documents", "Image-Line", "FL Studio", "Settings",
                        "Piano roll scripts")


def settings_folder():
    return os.path.dirname(default_folder())


def install_probe():
    """One-time probe of FL's scripting (see probe/): a MIDI script and a piano roll script."""
    settings = settings_folder()
    if not os.path.isdir(settings):
        raise SystemExit("FL Studio user settings not found at %s" % settings)
    probe = os.path.join(os.path.dirname(os.path.abspath(__file__)), "probe")
    hardware = os.path.join(settings, "Hardware", "R9 Chords Probe")
    scripts = os.path.join(settings, "Piano roll scripts", "R9")
    os.makedirs(hardware, exist_ok=True)
    os.makedirs(scripts, exist_ok=True)
    shutil.copyfile(os.path.join(probe, "device_R9ChordsProbe.py"), os.path.join(hardware, "device_R9ChordsProbe.py"))
    shutil.copyfile(os.path.join(probe, "R9 Probe.pyscript"), os.path.join(scripts, "R9 Probe.pyscript"))
    print("Installed the probe:")
    print("  MIDI script:        %s" % hardware)
    print("  Piano roll script:  %s" % os.path.join(scripts, "R9 Probe.pyscript"))


def main():
    if "--probe" in sys.argv[1:]:
        install_probe()
        return
    folder = sys.argv[1] if len(sys.argv) > 1 else default_folder()
    settings = os.path.dirname(folder.rstrip("/\\"))
    if len(sys.argv) <= 1 and not os.path.isdir(settings):
        raise SystemExit("FL Studio user settings not found at %s. Pass the scripts folder as an argument." % settings)
    built = build.build()
    os.makedirs(folder, exist_ok=True)
    target = os.path.join(folder, os.path.basename(built))
    shutil.copyfile(built, target)
    old = os.path.join(folder, "R9", os.path.basename(built))  # earlier versions installed here
    if os.path.exists(old):
        os.remove(old)
    print("Installed %s" % target)
    print("In FL Studio: piano roll > Tools > Scripts > R9 Bass to Chords (then Ctrl+Alt+Y runs it again)")


if __name__ == "__main__":
    main()
