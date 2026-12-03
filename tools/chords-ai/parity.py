"""Check the exported TorchScript models against the original Python pipelines,
and spell out the host-side steps the app does in Rust (chunking, stitching,
peak picking, HMM decoding).

    .venv/bin/python tools/chords-ai/parity.py --models dist/chords song1.wav song2.mp3

For each song: chords from the exported models vs lv-chordia's own
chord_recognition() (share of time with the same label), and beats vs
beat_this' File2Beats (share of beats within 20 ms).
"""

import argparse
import json
import math
import pathlib
import time

import librosa
import numpy as np
import torch

SR = 22050
HOP = 512
CHORD_MARGIN = 20 * SR  # samples of context dropped at each side of a chord chunk
BEAT_BORDER = 6  # frames, as beat_this' split_predict_aggregate
DIFF_PENALTY = 30.0  # lv-chordia XHMMDecoder.diff_trans_penalty


def run_model(model, chunk, n):
    x = torch.zeros(1, 2, n)
    x[0, :, : len(chunk)] = torch.from_numpy(chunk)
    with torch.no_grad():
        return model(x).reshape(-1).numpy()


def chord_starts(length, n):
    """Chunk starts (samples): 120 s chunks overlapping by 2 x 20 s; the last
    one ends at the song's end so no chunk holds silence (it would change the
    network's normalisation). Songs shorter than a chunk are looped to fill it."""
    if length <= n:
        return [0]
    step = n - 2 * CHORD_MARGIN
    starts = list(range(0, length - n, step)) + [length - n]
    return starts


def chord_probs(model, y, info):
    """Frame probabilities [frames, 100] for the whole song. Each frame comes
    from the chunk where it is furthest from the chunk's edges."""
    n = info["chord_samples"]
    width = sum(info["heads"])
    frames = 1 + len(y) // HOP
    out = np.zeros((frames, width), dtype=np.float32)
    best = np.full(frames, -1)
    for start in chord_starts(len(y), n):
        chunk = y[start : start + n]
        if len(chunk) < n:
            chunk = np.tile(chunk, n // len(chunk) + 1)[:n]
        probs = run_model(model, chunk, n)[: info["chord_frames"] * width].reshape(-1, width)
        first = start // HOP
        count = min(frames - first, len(y[start : start + n]) // HOP + 1, len(probs))
        index = np.arange(first, first + count)
        local = index - first
        distance = np.minimum(local, (min(n, len(y) - start)) // HOP - local)
        better = distance > best[index]
        out[index[better]] = probs[local[better]]
        best[index[better]] = distance[better]
    return out


def beat_logits(model, y, info):
    """Frame logits [frames, 2] at 50 fps, as beat_this' split_predict_aggregate."""
    n, size = info["beat_samples"], info["beat_frames"]
    frames = 1 + len(y) // 441
    out = np.full((frames, 2), -1000.0, dtype=np.float32)
    starts = list(range(-BEAT_BORDER, frames - BEAT_BORDER, size - 2 * BEAT_BORDER))
    if frames > size - 2 * BEAT_BORDER:
        starts[-1] = frames - (size - BEAT_BORDER)
    for s in reversed(starts):  # later chunks first, earlier ones overwrite (as beat_this)
        a = max(s, 0)
        chunk = y[a * 441 : a * 441 + n]
        logits = run_model(model, chunk, n)[: size * 2].reshape(size, 2)
        if s < 0:
            logits = np.concatenate([np.full((-s, 2), -1000.0, np.float32), logits])[:size]
        lo, hi = s + BEAT_BORDER, min(frames, s + size - BEAT_BORDER)
        out[max(lo, 0):hi] = logits[max(lo, 0) - s : hi - s]
    return out


def peaks(logits):
    """beat_this' minimal postprocessing: local maxima over 7 frames above 0,
    adjacent frames merged into their mean."""
    padded = np.pad(logits, 3, constant_values=-np.inf)
    window = np.lib.stride_tricks.sliding_window_view(padded, 7)
    frames = np.nonzero((logits == window.max(1)) & (logits > 0))[0]
    result, group = [], []
    for f in frames:
        if group and f - group[-1] > 1:
            result.append(np.mean(group))
            group = []
        group.append(f)
    if group:
        result.append(np.mean(group))
    return np.array(result) / 50.0


def beats_from(logits):
    beats = peaks(logits[:, 0])
    downs = peaks(logits[:, 1])
    if len(beats):  # snap downbeats to the nearest beat (beat_this does the same)
        downs = np.unique(beats[np.abs(beats[None, :] - downs[:, None]).argmin(1)]) if len(downs) else downs
    return beats, downs


def decode(probs, vocab, heads):
    """lv-chordia's XHMMDecoder.decode (no beat constraint): Viterbi over the
    vocabulary with a fixed penalty for changing chord."""
    bounds = np.cumsum((0,) + tuple(heads))
    head = [probs[:, bounds[i] : bounds[i + 1]] for i in range(6)]
    logp = np.zeros((len(probs), len(vocab)), dtype=np.float64)
    for j, (_, triad, bass, *ext) in enumerate(vocab):
        lp = np.log(head[0][:, triad])
        if bass >= 0:
            lp = lp + np.log(head[1][:, bass])
        for k, e in enumerate(ext):
            if e >= 0:
                lp = lp + np.log(head[2 + k][:, e])
        logp[:, j] = lp
    n, m = logp.shape
    score = np.full(m, -np.inf)
    score[0] = 0
    score += logp[0]
    back = np.zeros((n, m), dtype=np.int32)
    for t in range(1, n):
        best = int(np.argmax(score))
        stay = score
        change = score[best] - DIFF_PENALTY
        use_stay = stay > change
        back[t] = np.where(use_stay, np.arange(m), best)
        score = np.maximum(stay, change) + logp[t]
    path = [int(np.argmax(score))]
    for t in range(n - 1, 0, -1):
        path.append(back[t, path[-1]])
    path.reverse()
    names = [vocab[i][0] for i in path]
    segments, start = [], 0
    for i in range(n):
        if i + 1 == n or names[i + 1] != names[i]:
            segments.append((start * HOP / SR, (i + 1) * HOP / SR, names[i]))
            start = i + 1
    return segments


def at_frames(segments, n):
    labels = [None] * n
    for a, b, name in segments:
        for i in range(int(round(a * SR / HOP)), min(n, int(round(b * SR / HOP)))):
            labels[i] = name
    return labels


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--models", type=pathlib.Path, required=True)
    parser.add_argument("songs", nargs="+")
    args = parser.parse_args()
    info = json.loads((args.models / "info.json").read_text())
    vocab = json.loads((args.models / "chord_list.json").read_text())
    chords = torch.jit.load(str(args.models / "chords.ts.pt"))
    beats = torch.jit.load(str(args.models / "beats.ts.pt"))

    from beat_this.inference import File2Beats
    from lv_chordia.chord_recognition import chord_recognition

    reference_beats = File2Beats(checkpoint_path="final0", device="cpu", dbn=False)
    for song in args.songs:
        y, _ = librosa.load(song, sr=SR, mono=True)
        t = time.time()
        probs = chord_probs(chords, y, info)
        ours = decode(probs, vocab, info["heads"])
        t_chords = time.time() - t
        t = time.time()
        b, d = beats_from(beat_logits(beats, y, info))
        t_beats = time.time() - t
        theirs = chord_recognition(str(pathlib.Path(song).resolve()))
        n = len(probs)
        A = at_frames(ours, n)
        B = at_frames([(c["start_time"], c["end_time"], c["chord"]) for c in theirs], n)
        agree = np.mean([x == z for x, z in zip(A, B) if z is not None])
        rb, rd = reference_beats(song)
        near = np.mean([np.min(np.abs(b - x)) <= 0.02 for x in rb]) if len(b) and len(rb) else 0.0
        print("%s: chords %.1f%% same as lv-chordia (%.1fs), beats %.1f%% within 20 ms (%d vs %d, %.1fs), %.0f bpm"
              % (pathlib.Path(song).name, 100 * agree, t_chords, 100 * near, len(b), len(rb), t_beats,
                 60.0 / np.median(np.diff(b)) if len(b) > 1 else 0))


if __name__ == "__main__":
    main()
