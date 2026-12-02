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
    return os.path.join(os.path.expanduser("~"), "Documents", "Image-Line", "FL Studio", "Settings",
                        "Piano roll scripts", "R9")


def main():
    folder = sys.argv[1] if len(sys.argv) > 1 else default_folder()
    settings = os.path.dirname(os.path.dirname(folder.rstrip("/\\")))
    if len(sys.argv) <= 1 and not os.path.isdir(settings):
        raise SystemExit("FL Studio user settings not found at %s. Pass the scripts folder as an argument." % settings)
    built = build.build()
    os.makedirs(folder, exist_ok=True)
    target = os.path.join(folder, os.path.basename(built))
    shutil.copyfile(built, target)
    print("Installed %s" % target)
    print("In FL Studio: piano roll > Tools > Scripts > R9 > R9 Bass to Chords")


if __name__ == "__main__":
    main()
