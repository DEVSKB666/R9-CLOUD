"""Package stem-separation assets and write stems-manifest.json.

Runtime folder → flat zip (shim + libtorch shared libraries only):

    python tools/stems/package_assets.py runtime <platform> <dir> <out_dir>
        platform: macos-aarch64 | macos-x86_64 | windows-x86_64

Manifest from the packaged files (url = base URL + file name, or a local
path when --local is given, for testing with R9_STEMS_MANIFEST):

    python tools/stems/package_assets.py manifest <out_dir> <base_url|--local> [published.json]

With published.json, runtimes of platforms not built this time are kept from
the published manifest, so a missing runner never removes a platform.
"""

import hashlib
import json
import pathlib
import sys
import zipfile

LIB_SUFFIX = {"macos": ".dylib", "windows": ".dll", "linux": ".so"}
SHIM = {"macos": "libr9stems.dylib", "windows": "r9stems.dll", "linux": "libr9stems.so"}
# Python bindings and test helpers are not needed by the shim.
SKIP = ("torch_python", "libshm", "shm.dll", "_C")


def sha256(path: pathlib.Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def runtime(platform: str, src: pathlib.Path, out: pathlib.Path) -> None:
    os_name = platform.split("-")[0]
    suffix = LIB_SUFFIX[os_name]
    files = sorted(
        p
        for p in src.iterdir()
        if p.is_file() and p.name.endswith(suffix) and not any(s in p.name for s in SKIP)
    )
    names = {p.name for p in files}
    assert SHIM[os_name] in names, f"{SHIM[os_name]} missing in {src}"
    out.mkdir(parents=True, exist_ok=True)
    target = out / f"runtime-{platform}.zip"
    with zipfile.ZipFile(target, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for p in files:
            info = zipfile.ZipInfo(p.name)
            info.external_attr = (0o755 << 16)
            info.compress_type = zipfile.ZIP_DEFLATED
            z.writestr(info, p.read_bytes())
    print(f"{target.name}: {len(files)} files, {target.stat().st_size / 1e6:.1f} MB")


def manifest(out: pathlib.Path, base: str, published: pathlib.Path | None = None) -> None:
    def asset(path: pathlib.Path) -> dict:
        url = str(path.resolve()) if base == "--local" else f"{base.rstrip('/')}/{path.name}"
        return {"url": url, "sha256": sha256(path), "size": path.stat().st_size}

    model = out / "htdemucs.ts.pt"
    assert model.is_file(), "put htdemucs.ts.pt next to the runtime zips"
    data = {
        "version": 1,
        "model": asset(model),
        "runtimes": {
            p.stem.removeprefix("runtime-"): asset(p) for p in sorted(out.glob("runtime-*.zip"))
        },
    }
    if published and published.is_file():
        old = json.loads(published.read_text() or "{}")
        for platform, entry in (old.get("runtimes") or {}).items():
            data["runtimes"].setdefault(platform, entry)
    (out / "stems-manifest.json").write_text(json.dumps(data, indent=2))
    print(json.dumps(data, indent=2))


if __name__ == "__main__":
    cmd = sys.argv[1]
    if cmd == "runtime":
        runtime(sys.argv[2], pathlib.Path(sys.argv[3]), pathlib.Path(sys.argv[4]))
    elif cmd == "manifest":
        manifest(pathlib.Path(sys.argv[2]), sys.argv[3], pathlib.Path(sys.argv[4]) if len(sys.argv) > 4 else None)
    else:
        raise SystemExit(__doc__)
