import { useEffect, useMemo, useState } from "react";
import { ArrowLeft, ExternalLink, Pause, Play, Sparkles } from "lucide-react";
import { motion } from "motion/react";
import { call, remote } from "../../api";
import { t } from "../../i18n";
import { usePlayback } from "../../hooks/playback";
import type { Workspace } from "../../hooks/useWorkspace";
import type { Sample } from "../../types";
import { PackArt } from "../../Waveform";
import { BlurText, SpotlightCard } from "../reactbits";
import { PackCard } from "../workspace/Library";
import { SoundSculpture } from "./SoundSculpture";

export type Artist = {
  slug: string;
  name: string;
  kind: "official" | "inspired";
  tagline: string;
  genres: string[];
  palette: string[];
  heroImage: string;
  packIds: string[];
  signatureIds: string[];
  bio?: string;
  links?: string[];
  dna?: { instruments: Record<string, number>; characters: Record<string, number>; kinds: Record<string, number> };
};

const DEFAULT_PALETTE = ["#FFB23F", "#7CF0D6", "#8B7BFF"];

function paletteOf(a: Artist) {
  return a.palette.length ? a.palette : DEFAULT_PALETTE;
}

/** Energy per segment from a sound's inline waveform, for the sculpture. */
function levelsOf(sample: Sample | undefined): number[] {
  const peaks = sample?.waveform;
  if (peaks?.length) return peaks.map((v) => Math.min(1, Math.abs(v)));
  return [];
}

export function ArtistsPage({ w }: { w: Workspace }) {
  const [artists, setArtists] = useState<Artist[] | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const [error, setError] = useState(false);
  useEffect(() => {
    remote<{ artists: Artist[] }>("GET", "/v1/artists")
      .then((r) => setArtists(r.artists))
      .catch(() => { setArtists([]); setError(true); });
  }, []);
  if (open) return <ArtistPage slug={open} w={w} onBack={() => setOpen(null)} />;
  return (
    <section className="page-layout artists-index">
      <div className="page-heading">
        <div>
          <BlurText text={t("Artists & collections")} className="page-title" />
          <p>{t("Signature sounds, curated by style.")}</p>
        </div>
      </div>
      {artists === null && <p className="similar-note">{t("Loading…")}</p>}
      {artists?.length === 0 && (
        <div className="empty-state">
          <Sparkles size={28} />
          <h2>{t(error ? "Artists are not available right now" : "No artist pages yet")}</h2>
          <p>{t("The owner can create artist pages and style collections in the Owner console.")}</p>
        </div>
      )}
      <div className="artist-grid">
        {artists?.map((a, i) => (
          <motion.button
            key={a.slug}
            type="button"
            className="artist-card"
            style={{ "--a1": paletteOf(a)[0], "--a2": paletteOf(a)[1] ?? paletteOf(a)[0] } as React.CSSProperties}
            initial={{ opacity: 0, y: 18 }}
            animate={{ opacity: 1, y: 0 }}
            transition={{ delay: Math.min(i, 12) * 0.05, duration: 0.4, ease: [0.2, 0.8, 0.2, 1] }}
            onClick={() => setOpen(a.slug)}
          >
            {a.kind === "official" && a.heroImage ? (
              <img src={a.heroImage} alt="" loading="lazy" />
            ) : (
              <span className="artist-card-art" aria-hidden="true" />
            )}
            <span className="artist-card-text">
              <small>{t(a.kind === "official" ? "Artist" : "Sound collection")}</small>
              <strong>{a.name}</strong>
              {a.tagline && <em>{a.tagline}</em>}
            </span>
          </motion.button>
        ))}
      </div>
    </section>
  );
}

function ArtistPage({ slug, w, onBack }: { slug: string; w: Workspace; onBack: () => void }) {
  const [artist, setArtist] = useState<Artist | null>(null);
  const [signature, setSignature] = useState<Sample[]>([]);
  const playback = usePlayback();
  useEffect(() => {
    let active = true;
    remote<Artist>("GET", `/v1/artists/${slug}`)
      .then(async (a) => {
        if (!active) return;
        setArtist(a);
        const sounds = await call<Sample[]>("samples_by_ids", { ids: a.signatureIds }).catch(() => []);
        if (active) setSignature(sounds);
      })
      .catch(() => active && setArtist(null));
    return () => { active = false; };
  }, [slug]);
  const playingSignature = signature.find((s) => s.id === playback.sampleId);
  const levels = useMemo(() => levelsOf(playingSignature ?? signature[0]), [playingSignature, signature]);
  const packs = useMemo(() => w.packs.filter((p) => artist?.packIds.includes(p.id)), [w.packs, artist]);
  if (!artist) return <section className="page-layout"><p className="similar-note">{t("Loading…")}</p></section>;
  const palette = paletteOf(artist);
  const dnaTotal = Object.values(artist.dna?.instruments ?? {}).reduce((a, b) => a + b, 0) || 1;
  const dna = Object.entries(artist.dna?.instruments ?? {}).sort((a, b) => b[1] - a[1]).slice(0, 6);
  return (
    <section className="artist-page" style={{ "--a1": palette[0], "--a2": palette[1] ?? palette[0], "--a3": palette[2] ?? palette[0] } as React.CSSProperties}>
      <header className="artist-hero">
        {artist.kind === "official" && artist.heroImage && <img className="artist-hero-image" src={artist.heroImage} alt="" />}
        <SoundSculpture levels={levels} palette={palette} playing={!!playingSignature && playback.playing} seed={artist.slug} />
        <button type="button" className="artist-back" onClick={onBack}><ArrowLeft size={16} />{t("All artists")}</button>
        <div className="artist-hero-text">
          <small>{t(artist.kind === "official" ? "Artist" : "Sound collection")}{artist.genres.length ? ` · ${artist.genres.join(" · ")}` : ""}</small>
          <BlurText text={artist.name} as="h1" by="letters" delay={28} className="artist-name" />
          {artist.tagline && <p>{artist.tagline}</p>}
          {signature[0] && (
            <button type="button" className="button primary artist-play" onClick={() => void w.toggle(playingSignature ?? signature[0])}>
              {playingSignature && playback.playing ? <Pause size={16} fill="currentColor" /> : <Play size={16} fill="currentColor" />}
              {t("Play signature sound")}
            </button>
          )}
        </div>
      </header>

      <div className="page-layout artist-body">
        {signature.length > 0 && (
          <section>
            <h2>{t("Signature sounds")}</h2>
            <div className="artist-signatures">
              {signature.map((s, i) => {
                const playing = playback.sampleId === s.id && playback.playing;
                return (
                  <motion.button
                    key={s.id}
                    type="button"
                    className={`artist-signature ${playing ? "is-playing" : ""}`}
                    initial={{ opacity: 0, y: 12 }}
                    animate={{ opacity: 1, y: 0 }}
                    transition={{ delay: i * 0.06 }}
                    onClick={() => void w.toggle(s)}
                  >
                    <PackArt small color={s.color} coverAssetId={s.coverAssetId} />
                    <span><strong>{s.name}</strong><small>{[s.bpm ? `${Math.round(s.bpm)} BPM` : "", s.key].filter(Boolean).join(" · ")}</small></span>
                    {playing ? <Pause size={16} fill="currentColor" /> : <Play size={16} fill="currentColor" />}
                  </motion.button>
                );
              })}
            </div>
          </section>
        )}

        {dna.length > 0 && (
          <SpotlightCard as="section" className="panel artist-dna">
            <h2>{t("Sound DNA")}</h2>
            <div className="artist-dna-bars">
              {dna.map(([name, n]) => (
                <div key={name}>
                  <span>{t(name)}</span>
                  <i style={{ width: `${(n / dnaTotal) * 100}%` }} />
                  <small>{Math.round((n / dnaTotal) * 100)}%</small>
                </div>
              ))}
            </div>
            {artist.dna?.characters && Object.keys(artist.dna.characters).length > 0 && (
              <p className="artist-dna-tags">
                {Object.entries(artist.dna.characters).sort((a, b) => b[1] - a[1]).slice(0, 5).map(([c]) => <em key={c}>{t(c)}</em>)}
              </p>
            )}
          </SpotlightCard>
        )}

        {packs.length > 0 && (
          <section>
            <h2>{t("Packs")}</h2>
            <div className="all-packs-grid">
              {packs.map((pack) => <PackCard key={pack.id} pack={pack} onOpen={() => w.openPack(pack.id)} />)}
            </div>
          </section>
        )}

        {artist.kind === "official" && (artist.bio || artist.links?.length) && (
          <section className="artist-about">
            <h2>{t("About")}</h2>
            {artist.bio && <p>{artist.bio}</p>}
            {artist.links?.map((l) => (
              <a key={l} href={l} target="_blank" rel="noreferrer"><ExternalLink size={14} /> {new URL(l).hostname}</a>
            ))}
          </section>
        )}
      </div>
    </section>
  );
}
