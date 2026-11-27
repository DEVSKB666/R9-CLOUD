"""Compare app stems (Rust pipeline + r9stems) with reference Demucs.

    .venv/bin/python tools/stems/parity.py <input.wav> <rust_out_dir> [--hq]

Runs `demucs.apply.apply_model(htdemucs, split=True, overlap=0.25, shifts=0)`
with separate.py's normalisation and reports, per stem, the SDR of the app
output against the reference (higher = closer; > 60 dB is numerically equal).
"""

import pathlib
import sys

import numpy as np
import soundfile as sf
import torch
from demucs.apply import apply_model
from demucs.pretrained import get_model


def sdr(ref: np.ndarray, est: np.ndarray) -> float:
    noise = ((ref - est) ** 2).sum()
    return 10 * np.log10(((ref**2).sum() + 1e-12) / (noise + 1e-12))


def main() -> None:
    inp, out_dir = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
    wav, sr = sf.read(str(inp), dtype="float32", always_2d=True)
    assert sr == 44100, "use a 44.1 kHz file for exact parity"
    if wav.shape[1] == 1:
        wav = np.repeat(wav, 2, axis=1)
    mix = torch.from_numpy(wav[:, :2].T.copy())
    model = get_model("htdemucs")
    model.eval()
    ref = mix.mean(0)
    norm = (mix - ref.mean()) / ref.std()
    with torch.no_grad():
        sources = apply_model(model, norm[None], shifts=0, split=True, overlap=0.25, progress=False)[0]
    sources = sources * ref.std() + ref.mean()
    names = {"drums": 0, "bass": 1, "instruments": 2, "vocals": 3}
    worst = float("inf")
    for name, idx in names.items():
        path = out_dir / f"{name}.wav"
        if not path.exists():
            continue
        est, _ = sf.read(str(path), dtype="float32", always_2d=True)
        r = sources[idx].numpy().T
        n = min(len(r), len(est))
        score = sdr(r[:n], est[:n])
        worst = min(worst, score)
        print(f"{name:12s} SDR vs reference: {score:7.2f} dB   max|diff| {np.abs(r[:n]-est[:n]).max():.2e}")
    print(f"worst: {worst:.2f} dB")
    sys.exit(0 if worst > 40 else 1)


if __name__ == "__main__":
    main()
