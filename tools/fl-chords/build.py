#!/usr/bin/env python3
"""Bundle the r9chords package into one FL Studio piano roll script.

FL Studio runs a single .pyscript file; importing sibling modules from it is not
documented, so every module is inlined in dependency order. Package-internal
imports are removed, other imports are hoisted to the top, and the build fails
if two modules define the same top-level name (one would silently replace the
other in the bundle).

Usage: python3 tools/fl-chords/build.py  ->  tools/fl-chords/dist/R9 Bass to Chords.pyscript
"""

import ast
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
PACKAGE = os.path.join(HERE, "r9chords")
ORDER = ("theory", "key", "segment", "styles", "harmonize", "voicing", "rhythm", "engine", "fl_entry")
OUTPUT = os.path.join(HERE, "dist", "R9 Bass to Chords.pyscript")
# The R9-CLOUD app embeds this copy (Chords page > Install in FL Studio).
APP_COPY = os.path.join(HERE, "..", "..", "src-tauri", "resources", "r9-bass-to-chords.pyscript")
# The app installs this into FL's Hardware folder (R9 Chords Link).
LINK = os.path.join(HERE, "link")
LINK_COPY = os.path.join(HERE, "..", "..", "src-tauri", "resources", "device_R9ChordsLink.py")
QUICK_COPY = os.path.join(HERE, "..", "..", "src-tauri", "resources", "r9-chords-next-pattern.pyscript")
VERSION = "1.0.0"

HEADER = '''"""R9 Bass to Chords v{version} - chords written from your bassline.

How to use (FL Studio 2024+, piano roll):
  1. Open the piano roll of your bass and select the bass notes (or nothing = whole pattern).
  2. Tools > Scripts > R9 Bass to Chords (then Ctrl+Alt+Y runs it again). Turn Style / Spice / Variation; the piano
     roll previews live. Press OK.
  3. The chords are selected: Ctrl+X, open your pad/keys channel, Ctrl+V.

Generated file - edit the r9chords package in R9-CLOUD tools/fl-chords and run build.py.
"""
'''


def _top_level_names(tree):
    names = set()
    for node in tree.body:
        if isinstance(node, (ast.FunctionDef, ast.ClassDef)):
            names.add(node.name)
        elif isinstance(node, ast.Assign):
            for target in node.targets:
                if isinstance(target, ast.Name):
                    names.add(target.id)
    return names


def _strip_imports(source, tree):
    """Remove every top-level import; return (body without them, external imports)."""
    lines = source.splitlines()
    drop = set()
    external = []
    for node in tree.body:
        if isinstance(node, (ast.Import, ast.ImportFrom)):
            for line in range(node.lineno, node.end_lineno + 1):
                drop.add(line)
            internal = isinstance(node, ast.ImportFrom) and (node.level > 0 or (node.module or "").startswith("r9chords"))
            if not internal:
                external.append("\n".join(lines[node.lineno - 1:node.end_lineno]))
    body = "\n".join(line for number, line in enumerate(lines, 1) if number not in drop)
    return body, external


def bundle_source(paths):
    """Inline the given module files in order (imports hoisted, duplicates refused)."""
    seen = {}
    imports = []
    parts = []
    for path in paths:
        module = os.path.splitext(os.path.basename(path))[0]
        with open(path, encoding="utf-8") as f:
            source = f.read()
        tree = ast.parse(source, path)
        for name in _top_level_names(tree):
            if name in seen and not name.startswith("__"):
                raise SystemExit("build: '%s' is defined in both %s.py and %s.py" % (name, seen[name], module))
            seen[name] = module
        body, external = _strip_imports(source, tree)
        for line in external:
            if line not in imports:
                imports.append(line)
        parts.append("# " + "=" * 20 + " %s " % module + "=" * 20 + "\n" + body.strip() + "\n")
    return "\n".join(imports) + "\n\n\n" + "\n\n".join(parts)


def build(output=OUTPUT):
    paths = [os.path.join(PACKAGE, module + ".py") for module in ORDER]
    bundle = HEADER.format(version=VERSION) + "\n" + bundle_source(paths)
    ast.parse(bundle, output)  # must still be valid Python
    os.makedirs(os.path.dirname(output), exist_ok=True)
    with open(output, "w", encoding="utf-8", newline="\n") as f:
        f.write(bundle)
    return output


QUICK_HEADER = '''"""R9 Chords to Next Pattern v{version} - one key: chords from the bass go into the next pattern.

Nothing to do here: press the R9-CLOUD shortcut in FL. Its "R9 Chords Link"
MIDI script runs this from the piano roll's Tools menu and moves the chords into
"<bass pattern> Chords" on the chords instrument.

Generated file - edit R9-CLOUD tools/fl-chords and run build.py.
"""
'''


def build_quick():
    """The no-dialog piano roll script used by the one-key flow."""
    engine = [os.path.join(PACKAGE, module + ".py") for module in ORDER if module != "fl_entry"]
    source = QUICK_HEADER.format(version=VERSION) + "\n" + bundle_source(engine + [os.path.join(LINK, "quick_entry.py")])
    ast.parse(source, QUICK_COPY)
    return source


def build_link():
    """The R9 Chords Link MIDI script (moves the chords between patterns)."""
    with open(os.path.join(LINK, "device_template.py"), encoding="utf-8") as f:
        device = f.read()
    ast.parse(device, LINK_COPY)
    return device


def sync_app_copy():
    """Write the bundle where the app embeds it; returns True when it changed."""
    built = build()
    with open(built, encoding="utf-8") as f:
        fresh = f.read()
    changed = False
    for path, text in ((APP_COPY, fresh), (LINK_COPY, build_link()), (QUICK_COPY, build_quick())):
        if path != APP_COPY and not text.isascii():
            raise SystemExit("build: %s must be plain ASCII (Windows may read it in the computer's own code page)" % path)
        current = None
        if os.path.exists(path):
            with open(path, encoding="utf-8") as f:
                current = f.read()
        if current != text:
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "w", encoding="utf-8", newline="\n") as f:
                f.write(text)
            changed = True
    return changed


if __name__ == "__main__":
    if len(sys.argv) > 1:
        target = build(sys.argv[1])
    else:
        target = build()
        if sync_app_copy():
            print("Updated the app's embedded copy: %s" % os.path.relpath(APP_COPY))
    print("Built %s (%d bytes)" % (target, os.path.getsize(target)))
