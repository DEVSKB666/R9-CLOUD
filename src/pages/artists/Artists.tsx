import { useEffect, useMemo, useState } from "react";
import { ArrowLeft, ExternalLink, Pause, Play, Sparkles } from "lucide-react";
import { motion } from "motion/react";
import { call, remote } from "../../lib/api";
import { readCached } from "../../lib/remoteCache";
import { t } from "../../lib/i18n";
import { usePlayback } from "../../hooks/playback";
import type { Workspace } from "../../hooks/useWorkspace";
import type { Sample } from "../../lib/types";
import { PackArt } from "../../components/ui/Waveform";
import { BlurText, SpotlightCard } from "../../components/reactbits";
import { PackCard } from "../packs/PackCard";
import { SoundSculpture } from "./SoundSculpture";
import { ArtistShowcase, DnaRadar, HeroCarousel, PackRail, ShowcaseArt, cardImage, type MatchedPack } from "./ArtistShow";

export type Artist = {
  slug: string;
  name: string;
  kind: "official" | "inspired";
  tagline: string;
  genres: string[];
  palette: string[];
  heroImage: string;
  images?: string[];
  referenceIds?: string[];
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

/** Owner photos (official pages only), with the legacy single hero image. */
export function photosOf(a: Artist): string[] {
  if (a.kind !== "official") return [];
  const all = [...(a.images ?? []), ...(a.heroImage ? [a.heroImage] : [])];
  return [...new Set(all)];
}

/** Energy per segment from a sound's inline waveform, for the sculpture. */
function levelsOf(sample: Sample | undefined): number[] {
  const peaks = sample?.waveform;
  if (peaks?.length) return peaks.map((v) => Math.min(1, Math.abs(v)));
  return [];
}

export function ArtistsPage({ w }: { w: Workspace }) {
  // Last known list first (instant), refreshed in the background.
  const [artists, setArtists] = useState<Artist[] | null>(() => readCached<{ artists: Artist[] }>("/v1/artists")?.data.artists ?? null);
  const [open, setOpen] = useState<string | null>(null);
  const [error, setError] = useState(false);
  useEffect(() => {
    remote<{ artists: Artist[] }>("GET", "/v1/artists")
      .then((r) => setArtists(r.artists))
      .catch(() => { setArtists((a) => a ?? []); setError(true); });
  }, []);
  // No photo (or a collection, which never shows one): a cover from its own
  // packs, else from its signature sounds.
  const [soundCovers, setSoundCovers] = useState<Record<string, string>>({});
  const needSounds = JSON.stringify((artists ?? []).filter((a) => !photosOf(a).length && !a.packIds.length).flatMap((a) => a.signatureIds));
  useEffect(() => {
    const ids: string[] = JSON.parse(needSounds);
    if (!ids.length) return;
    let active = true;
    call<Sample[]>("samples_by_ids", { ids })
      .then((sounds) => active && setSoundCovers(Object.fromEntries(sounds.flatMap((s) => (s.coverAssetId ? [[s.id, s.coverAssetId]] : [])))))
      .catch(() => {});
    return () => { active = false; };
  }, [needSounds, w.catalogRevision]);
  const coverOf = (a: Artist) =>
    w.packs.find((p) => p.coverAssetId && a.packIds.includes(p.id))?.coverAssetId ?? soundCovers[a.signatureIds.find((id) => soundCovers[id]) ?? ""];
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
          <p>{t("The owner can create artist pages and style collections in the Admin Web.")}</p>
        </div>
      )}
      {artists && artists.length > 0 && (
        <ArtistShowcase
          items={artists.slice(0, 6).map((a) => ({
            slug: a.slug, name: a.name, tagline: a.tagline, genres: a.genres, palette: paletteOf(a), kind: a.kind,
            image: photosOf(a)[0] ? cardImage(photosOf(a)[0]) : undefined, coverId: coverOf(a) ?? undefined,
          }))}
          onOpen={setOpen}
        />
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
            {/* The window shows only local images: the photo comes from the app's copy. */}
            <ShowcaseArt url={photosOf(a)[0] ? cardImage(photosOf(a)[0]) : undefined} coverId={coverOf(a) ?? undefined} />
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
  const [artist, setArtist] = useState<Artist | null>(() => readCached<Artist>(`/v1/artists/${slug}`)?.data ?? null);
  const [signature, setSignature] = useState<Sample[]>([]);
  const [matching, setMatching] = useState<MatchedPack[]>(() => readCached<{ packs: MatchedPack[] }>(`/v1/artists/${slug}/matching-packs`)?.data.packs ?? []);
  const playback = usePlayback();
  useEffect(() => {
    let active = true;
    remote<{ packs: MatchedPack[] }>("GET", `/v1/artists/${slug}/matching-packs`)
      .then((r) => active && setMatching(Array.isArray(r?.packs) ? r.packs : []))
      .catch(() => {});
    return () => { active = false; };
  }, [slug]);
  useEffect(() => {
    let active = true;
    remote<Artist>("GET", `/v1/artists/${slug}`)
      .then(async (a) => {
        if (!active) return;
        setArtist(a);
        const sounds = await call<Sample[]>("samples_by_ids", { ids: a.signatureIds }).catch(() => []);
        if (active) setSignature(sounds);
      })
      .catch(() => active && setArtist((a) => a));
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
        <HeroCarousel images={photosOf(artist)} name={artist.name} />
        <SoundSculpture levels={levels} palette={palette} playing={!!playingSignature && playback.playing} seed={artist.slug} />
        <button type="button" className="artist-back" onClick={onBack}><ArrowLeft size={16} />{t("All artists")}</button>
        <div className="artist-hero-text">
          <small>{t(artist.kind === "official" ? "Artist" : "Sound collection")}</small>
          <BlurText text={artist.name} as="h1" by="letters" delay={28} className="artist-name" />
          {artist.tagline && <p>{artist.tagline}</p>}
          {artist.genres.length > 0 && (
            <div className="artist-genres">
              {artist.genres.map((g) => (
                <button key={g} type="button" className="artist-genre" onClick={() => w.searchFor(g)} title={t("Find sounds in this genre")}>{g}</button>
              ))}
            </div>
          )}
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
            <div className="artist-dna-layout">
            <DnaRadar mix={dna} palette={palette} />
            <div className="artist-dna-bars">
              {dna.map(([name, n]) => (
                <div key={name}>
                  <span>{t(name)}</span>
                  <i style={{ width: `${(n / dnaTotal) * 100}%` }} />
                  <small>{Math.round((n / dnaTotal) * 100)}%</small>
                </div>
              ))}
            </div>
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

        {matching.length > 0 && (
          <section>
            <h2>{t("Packs in this style")}</h2>
            <p className="similar-note">{t("Matched by listening to the audio. These packs share the sound; they are not the artist's own releases.")}</p>
            <PackRail
              packs={matching}
              onOpen={(id) => w.openPack(id)}
              renderArt={(m) => {
                const pack = w.packs.find((p) => p.id === m.id);
                return <PackArt color={pack?.color} name={m.title} coverAssetId={pack?.coverAssetId} />;
              }}
            />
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
