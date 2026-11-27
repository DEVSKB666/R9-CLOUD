"""Export Meta's open-source HTDemucs weights to TorchScript for r9stems.

    python -m venv .venv && .venv/bin/pip install torch demucs
    .venv/bin/python tools/stems/export_htdemucs.py --out dist/stems/htdemucs.ts.pt

The traced module takes a float32 tensor [1, 2, 343980] (7.8 s of 44.1 kHz
stereo, already normalised) and returns [1, 4, 2, 343980] in the order
drums, bass, other, vocals. Weights: https://github.com/facebookresearch/demucs
(MIT licence).
"""

import argparse
import hashlib
import json
import pathlib

import torch
from demucs.pretrained import get_model

SEGMENT = int(7.8 * 44100)


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--name", default="htdemucs")
    parser.add_argument("--out", type=pathlib.Path, required=True)
    args = parser.parse_args()

    bag = get_model(args.name)
    model = bag.models[0] if hasattr(bag, "models") else bag
    model.eval()
    assert list(model.sources) == ["drums", "bass", "other", "vocals"], model.sources
    assert model.samplerate == 44100 and model.audio_channels == 2
    print("segment", float(model.segment), "frames", SEGMENT)

    torch.manual_seed(0)
    example = torch.randn(1, 2, SEGMENT)
    with torch.no_grad():
        traced = torch.jit.trace(model, example, check_trace=False)
        traced = torch.jit.freeze(traced.eval())
        probe = torch.randn(1, 2, SEGMENT) * 0.5
        eager = model(probe)
        script = traced(probe)
    diff = (eager - script).abs().max().item()
    print("max |eager - torchscript| =", diff)
    assert script.shape == (1, 4, 2, SEGMENT), script.shape
    assert diff < 1e-4, diff

    args.out.parent.mkdir(parents=True, exist_ok=True)
    traced.save(str(args.out))
    digest = hashlib.sha256(args.out.read_bytes()).hexdigest()
    meta = {
        "name": args.name,
        "file": args.out.name,
        "sha256": digest,
        "size": args.out.stat().st_size,
        "segment_frames": SEGMENT,
        "sources": list(model.sources),
        "torch": torch.__version__,
    }
    args.out.with_suffix(".json").write_text(json.dumps(meta, indent=2))
    print(json.dumps(meta, indent=2))


if __name__ == "__main__":
    main()
