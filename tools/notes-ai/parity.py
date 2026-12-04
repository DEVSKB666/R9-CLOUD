"""Check the app's Basic Pitch port against Spotify's own code.

    python -m venv .venv && .venv/bin/pip install onnxruntime numpy scipy librosa pretty_midi && .venv/bin/pip install --no-deps basic-pitch
    R9_DUMP=/tmp/p cargo test -p samplevault-library --lib notes_ai::tests::dump -- --ignored
    .venv/bin/python tools/notes-ai/parity.py /tmp/p crates/library/models/basic-pitch/nmp.onnx
"""
import json, sys, numpy as np, onnxruntime as ort
from basic_pitch import note_creation as nc
D = sys.argv[1]
audio = np.fromfile(D + "/audio.f32", dtype="<f4")
sess = ort.InferenceSession(sys.argv[2])
W, OV = 43844, 30 * 256
hop = W - OV
orig = len(audio)
a = np.concatenate([np.zeros(OV // 2, np.float32), audio])
outs = {"note": [], "onset": []}
for i in range(0, len(a), hop):
    w = a[i:i + W]
    w = np.pad(w, (0, W - len(w)))[None, :, None].astype(np.float32)
    r = sess.run(None, {"serving_default_input_2:0": w})
    names = [o.name for o in sess.get_outputs()]
    d = dict(zip(names, r))
    outs["note"].append(d["StatefulPartitionedCall:1"][0])
    outs["onset"].append(d["StatefulPartitionedCall:2"][0])
def unwrap(x):
    x = np.stack(x)[:, 15:-15, :]
    x = x.reshape(-1, 88)
    return x[: int(np.floor(orig * (86 / 22050)))]
note, onset = unwrap(outs["note"]), unwrap(outs["onset"])
rf = np.fromfile(D + "/frames.f32", dtype="<f4").reshape(-1, 88)
ro = np.fromfile(D + "/onsets.f32", dtype="<f4").reshape(-1, 88)
print("shapes", note.shape, rf.shape, "max diff note", np.abs(note - rf).max(), "onset", np.abs(onset - ro).max())
ev = nc.output_to_notes_polyphonic(note, onset, onset_thresh=0.5, frame_thresh=0.3, min_note_len=11,
                                   infer_onsets=True, max_freq=None, min_freq=None, melodia_trick=True, energy_tol=11)
ref = sorted((int(s), int(e), int(p), round(float(a), 4)) for s, e, p, a in ev)
mine = sorted((s, e, p, round(a, 4)) for s, e, p, a in json.load(open(D + "/notes.json")))
print("ref ", ref)
print("mine", mine)
print("same", ref == mine)
