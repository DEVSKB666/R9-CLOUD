"""librosa.hybrid_cqt (as lv-chordia calls it) in plain torch ops, so it can be
traced into TorchScript and run by the r9stems runtime without librosa.

The filter bases come from librosa itself at export time; only the 2:1
resampling differs (a windowed-sinc FIR instead of soxr).
"""

import math

import librosa
import numpy as np
import scipy.signal
import torch
from librosa import filters
from librosa.core import constantq as cq

SR = 22050
HOP = 512
BPO = 36
N_BINS = 288
FMIN = librosa.note_to_hz("F#0")
HALF_TAPS = 64  # FIR half length for 2:1 downsampling (same output as 255, 30x faster)


def _vqt_filter_fft(*args, **kwargs):
    return cq.__dict__["__vqt_filter_fft"](*args, **kwargs)


def halfband():
    taps = scipy.signal.firwin(2 * HALF_TAPS + 1, 0.5 * 0.96, window=("kaiser", 12.0))
    return torch.tensor(taps, dtype=torch.float32)


class HybridCQT(torch.nn.Module):
    def __init__(self, tuning=0.0):
        super().__init__()
        fmin = FMIN * 2.0 ** (tuning / BPO)
        freqs = librosa.cqt_frequencies(N_BINS, fmin=fmin, bins_per_octave=BPO)
        alpha = filters._relative_bandwidth(freqs=freqs)
        lengths, _ = filters.wavelet_lengths(freqs=freqs, sr=SR, filter_scale=1, window="hann", alpha=alpha)
        pseudo = 2.0 ** np.ceil(np.log2(lengths)) < 2 * HOP
        n_pseudo = int(pseudo.sum())
        n_full = N_BINS - n_pseudo
        self.n_pseudo = n_pseudo
        # pseudo part: |basis| @ |STFT(hann)| / sqrt(n_fft)
        pf = freqs[pseudo]
        pa = filters._relative_bandwidth(freqs=freqs)[pseudo] if False else alpha[pseudo]
        basis, n_fft, _ = _vqt_filter_fft(SR, pf, 1, 1, 0.01, hop_length=HOP, window="hann", dtype=np.complex64, alpha=pa)
        basis = np.abs(basis.toarray() if hasattr(basis, "toarray") else basis)
        self.p_fft = int(n_fft)
        self.register_buffer("p_basis", torch.tensor(basis / math.sqrt(n_fft), dtype=torch.float32))
        self.register_buffer("p_window", torch.hann_window(self.p_fft, periodic=True))
        # full part (librosa.cqt on the lower bins)
        ffreqs = freqs[:n_full]
        falpha = alpha[:n_full]
        flen, cutoff = filters.wavelet_lengths(freqs=ffreqs, sr=SR, filter_scale=1, window="hann", alpha=falpha)
        n_oct = int(math.ceil(n_full / BPO))
        early = cq.__dict__["__early_downsample_count"](SR / 2.0, cutoff, HOP, n_oct)
        self.early = int(early)
        sr = SR / 2 ** early
        hop = HOP // 2 ** early
        self.octaves = []
        bases_re, bases_im, ffts, hops, halve = [], [], [], [], []
        for i in range(n_oct):
            sl = slice(-BPO, None) if i == 0 else slice(-BPO * (i + 1), -BPO * i)
            fo = ffreqs[sl]
            ao = falpha[sl]
            b, nf, _ = _vqt_filter_fft(sr, fo, 1, 1, 0.01, window="hann", dtype=np.complex64, alpha=ao)
            b = (b.toarray() if hasattr(b, "toarray") else b) * math.sqrt(SR / (SR / 2 ** early)) if False else (b.toarray() if hasattr(b, "toarray") else b)
            b = b * math.sqrt((SR / 2 ** early) / sr)
            bases_re.append(torch.tensor(b.real, dtype=torch.float32))
            bases_im.append(torch.tensor(b.imag, dtype=torch.float32))
            ffts.append(int(nf))
            hops.append(int(hop))
            more = i < n_oct - 1 and hop % 2 == 0 and ffreqs[sl.start - 1] <= sr / 5 if i < n_oct - 1 else False
            halve.append(bool(more))
            if more:
                hop //= 2
                sr /= 2.0
        self.n_full = n_full
        self.ffts = ffts
        self.hops = hops
        self.halve = halve
        self.bases_re = torch.nn.ParameterList([torch.nn.Parameter(t, requires_grad=False) for t in bases_re])
        self.bases_im = torch.nn.ParameterList([torch.nn.Parameter(t, requires_grad=False) for t in bases_im])
        self.register_buffer("fir", halfband().view(1, 1, -1))
        self.register_buffer("scale", torch.tensor(1.0 / np.sqrt(flen), dtype=torch.float32).view(-1, 1))

    def down2(self, y):
        """y: [1, n] -> [1, ceil(n/2)] at half the rate (amplitude x sqrt 2, as librosa scale=True)."""
        y = torch.nn.functional.pad(y.view(1, 1, -1), (HALF_TAPS, HALF_TAPS))
        y = torch.nn.functional.conv1d(y, self.fir, stride=2)
        return y.view(1, -1) * math.sqrt(2.0)

    def forward(self, y):
        """y: [1, n] mono at 22.05 kHz -> [frames, 288] magnitudes (as hybrid_cqt(...).T)."""
        # pseudo (top bins)
        d = torch.stft(y, self.p_fft, HOP, window=self.p_window, center=True, pad_mode="constant", return_complex=True)
        top = self.p_basis @ d.abs()[0]  # [n_pseudo, frames]
        # full (lower bins)
        z = y
        for _ in range(self.early):
            z = self.down2(z) * math.sqrt(2.0)  # librosa's early downsample keeps the level
        rows = []
        for i in range(len(self.ffts)):
            nf = self.ffts[i]
            d = torch.stft(z, nf, self.hops[i], window=torch.ones(nf), center=True, pad_mode="constant", return_complex=True)[0]
            re = self.bases_re[i] @ d.real - self.bases_im[i] @ d.imag
            im = self.bases_re[i] @ d.imag + self.bases_im[i] @ d.real
            rows.append(torch.sqrt(re * re + im * im))
            if self.halve[i]:
                z = self.down2(z)
        frames = min([top.shape[1]] + [r.shape[1] for r in rows])
        full = torch.cat([r[:, :frames] for r in reversed(rows)], 0)
        full = full[-self.n_full:] * self.scale
        return torch.cat([full, top[:, :frames]], 0).T
