# AI similarity spike: EfficientAT `mn10_as` (Nov 2026)

**Decision: no-go for now.** The current DSP fingerprint (`crates/library/src/fingerprint.rs`)
stays in production. Re-run this spike before trying another model.

## Setup
- Model: EfficientAT `mn10_as` (MIT, AudioSet-trained, 960-d embedding plus 527 AudioSet tags).
  Input: the first 10 s of each preview, mono, 32 kHz; clips shorter than 1 s are padded.
- Data: 731 production previews, up to 30 per published pack (24 packs), plus the 28 reference
  sounds of the four artist drafts (illenium, said-the-sky, dabin, last-heroes).
- Hardware: Apple M1, PyTorch CPU, `torch.set_num_threads(1)` (one derive-worker core).

## Pack style ranking
This uses the same metric as `similar::packs_like`. Build a centroid of the reference sounds, then score each pack by its best 5 sounds, with the references themselves excluded. "Recall@5" is the number of reference-source packs that land in the top 5.

| Embedding (same 731 sounds) | Recall@5 | Distinct #1 across 4 artists |
|---|---|---|
| DSP, raw | 5/16 | 2/4 |
| DSP, catalog-centred (production) | 6/16 | 2/4 |
| AI, raw | 6/16 | 3/4 |
| AI, centred | 7/16 | 3/4 |

On the full catalog, the production DSP method scores 7/16 and the original raw centroid scored 3/16. The AI lists read better (Dabin puts the guitar packs at #1–2), but the measured gain is within noise.

## Instrument tags
Weak labels come from instrument words in the filenames (477 of 731 sounds have one). Each sound's first 3 tags are checked after excluding generic tags such as "Music" and "Musical instrument". Overall agreement is **74%**, against a target of 85%.

| Filename label | Agreement |
|---|---|
| Kick / drums | 86% |
| Piano / keys | 83% |
| Guitar | 66% |
| Vocal | 57% |
| 808 / bass | 37% |

## Speed
Median 24 ms per clip (p90 46 ms). This passes the 100 ms target, so the whole catalog could be backfilled in minutes.

## What would likely work better
- A music-specific embedding (CLAP-style audio–text models trained on music) instead of
  AudioSet event tagging. AudioSet treats "music" as one broad class.
- Fine-tuning a small head on R9's own labelled sounds (pack genre, filename instrument).
- More reference sounds per artist page. Seven references can't separate close styles.
