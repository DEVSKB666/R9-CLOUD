"""Export the chord and beat models to TorchScript for the r9stems runtime.

    python -m venv .venv && .venv/bin/pip install torch torchaudio librosa scipy einops \
        rotary-embedding-torch soxr
    git clone https://github.com/openmirlab/lv-chordia      # chords, MIT
    git clone https://github.com/CPJKU/beat_this            # beats, MIT (code and weights)
    .venv/bin/pip install -e lv-chordia --no-deps -e beat_this --no-deps
    .venv/bin/python tools/chords-ai/export.py --out dist/chords

The r9stems shim (native/r9stems/r9stems.cpp) feeds a float32 [1, 2, N] tensor
and expects [1, 4, 2, N] back, so both modules take audio in that shape and
pack their frame outputs at the start of the flat output:

- chords.ts.pt: N = CHORD_SAMPLES (120 s of 22.05 kHz audio, both channels
  the same mono signal). Output: CHORD_FRAMES x 100 probabilities (hop 512):
  triad (73) | bass (13) | 7th (4) | 9th (4) | 11th (3) | 13th (3), the mean
  of lv-chordia's 5-model ensemble (ISMIR 2019, Jiang et al.).
- beats.ts.pt: N = BEAT_SAMPLES (1500 frames of beat_this' 50 fps log-mel).
  Output: 1500 x 2 logits (beat, downbeat).

chord_list.json (the chord vocabulary the app's HMM decodes into) is written
next to them.
"""

import argparse
import hashlib
import importlib.resources
import json
import pathlib
import shutil
import sys

import torch
import torch.nn.functional as F

sys.path.insert(0, str(pathlib.Path(__file__).parent))
from cqt_torch import SR, HybridCQT  # noqa: E402

CHORD_SECONDS = 120
CHORD_SAMPLES = CHORD_SECONDS * SR
CHORD_FRAMES = 1 + CHORD_SAMPLES // 512
HEADS = (73, 13, 4, 4, 3, 3)
BEAT_FRAMES = 1500
BEAT_SAMPLES = (BEAT_FRAMES - 1) * 441
BEAT_MODEL = "final0"


class Chords(torch.nn.Module):
    def __init__(self, nets):
        super().__init__()
        self.cqt = HybridCQT(0.0)
        self.nets = torch.nn.ModuleList(nets)

    def forward(self, x):
        n = x.shape[-1]
        mono = x.mean(1)  # [1, n]
        spec = self.cqt(mono)[:, 18:270].unsqueeze(0)  # lv-chordia's SHIFT_HIGH*SHIFT_STEP slice
        total = torch.zeros(spec.shape[1], sum(HEADS))
        for net in self.nets:
            heads = net(spec)
            total = total + torch.cat([F.softmax(h, dim=1) for h in heads], 1)
        probs = (total / len(self.nets)).reshape(-1)
        out = torch.zeros(8 * n)
        out[: probs.shape[0]] = probs
        return out.view(1, 4, 2, n)


class Beats(torch.nn.Module):
    def __init__(self, spect, model):
        super().__init__()
        self.spect = spect
        self.model = model

    def forward(self, x):
        n = x.shape[-1]
        mono = x.mean(1)[0]
        frames = self.model(self.spect(mono).unsqueeze(0))
        logits = torch.stack([frames["beat"][0], frames["downbeat"][0]], 1).reshape(-1)
        out = torch.zeros(8 * n)
        out[: logits.shape[0]] = logits
        return out.view(1, 4, 2, n)


def chord_nets():
    from lv_chordia.chord_recognition import load_ensemble

    nets = [member.net.eval() for member in load_ensemble(False)]
    for net in nets:
        net.use_gpu = False
    return nets


class ChordNetForward(torch.nn.Module):
    """ChordNet.forward without the NetworkBehavior device plumbing."""

    def __init__(self, net):
        super().__init__()
        self.audio_feature_block = net.audio_feature_block
        self.lstm1 = net.lstm1
        self.final_fc1 = net.final_fc1
        self.hidden = net.hidden_dim1 // 2
        self.splits = list(HEADS)

    def forward(self, x):
        x = self.audio_feature_block(x)
        zeros = torch.zeros(2, x.shape[0], self.hidden)
        x = self.lstm1(x, (zeros, zeros))[0]
        x = self.final_fc1(x).reshape(-1, sum(self.splits))
        return torch.split(x, self.splits, 1)


def chord_vocabulary():
    """[(name, triad index, bass index + 1, 7th, 9th, 11th, 13th)] as the HMM uses them."""
    from lv_chordia.extractors.xhmm_ismir import XHMMDecoder

    with importlib.resources.path("lv_chordia.data", "submission_chord_list.txt") as path:
        hmm = XHMMDecoder(template_file=str(path))
    rows = []
    for array, name in hmm.known_chord_array:
        if all(array[i] < HEADS[i] - (1 if i == 1 else 0) for i in range(6)):
            rows.append([name, int(array[0]), int(array[1]) + 1] + [int(v) for v in array[2:]])
    return rows


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--out", type=pathlib.Path, required=True)
    parser.add_argument("--base-url", help="where the files will be published (default: local paths, "
                        "for R9_CHORDS_MANIFEST=<out>/chords-manifest.json while developing)")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    torch.manual_seed(0)

    with torch.no_grad():
        chords = Chords([ChordNetForward(n) for n in chord_nets()]).eval()
        example = torch.randn(1, 2, CHORD_SAMPLES) * 0.1
        traced = torch.jit.freeze(torch.jit.trace(chords, example, check_trace=False).eval())
        traced.save(str(args.out / "chords.ts.pt"))

        from beat_this.inference import load_model
        from beat_this.preprocessing import LogMelSpect

        beats = Beats(LogMelSpect(), load_model(BEAT_MODEL, "cpu")).eval()
        example = torch.randn(1, 2, BEAT_SAMPLES) * 0.1
        traced = torch.jit.freeze(torch.jit.trace(beats, example, check_trace=False).eval())
        traced.save(str(args.out / "beats.ts.pt"))

    (args.out / "chord_list.json").write_text(json.dumps(chord_vocabulary()))
    # The models' MIT notices travel with them.
    shutil.copy(pathlib.Path(__file__).with_name("NOTICE.txt"), args.out / "NOTICE.txt")
    info = {
        "chord_samples": CHORD_SAMPLES,
        "chord_frames": CHORD_FRAMES,
        "heads": HEADS,
        "beat_samples": BEAT_SAMPLES,
        "beat_frames": BEAT_FRAMES,
        "sample_rate": SR,
    }
    for name in ("chords.ts.pt", "beats.ts.pt", "chord_list.json"):
        info[name] = {"sha256": sha(args.out / name), "size": (args.out / name).stat().st_size}
    (args.out / "info.json").write_text(json.dumps(info, indent=2))
    files = {}
    for name in ("chords.ts.pt", "beats.ts.pt", "chord_list.json", "info.json", "NOTICE.txt"):
        path = (args.out / name).resolve()
        url = args.base_url.rstrip("/") + "/" + name if args.base_url else str(path)
        files[name] = {"url": url, "sha256": sha(path), "size": path.stat().st_size}
    (args.out / "chords-manifest.json").write_text(json.dumps({"version": 1, "files": files}, indent=2))
    print(json.dumps(info, indent=2))


if __name__ == "__main__":
    main()
