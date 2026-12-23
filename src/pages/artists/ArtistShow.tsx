/**
 * Artist showcase pieces: full-bleed photo carousel (crossfade + Ken Burns), the
 * Sound DNA radar, the "packs in this style" rail and the featured-artist slider.
 * Motion follows the effects level: off/reduced → no auto-advance, no zoom.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { ChevronLeft, ChevronRight } from "lucide-react";
import { t } from "../../lib/i18n";
import { fetchCover } from "../../components/ui/Waveform";
import { useLocalImage, useLocalImages } from "../../lib/localImage";
import { useEffects } from "../../motion/EffectsProvider";
import { TiltedCard } from "../../components/reactbits";

const SLIDE_MS = 6500;

function useCalm() {
  const { level } = useEffects();
  const [reduced, setReduced] = useState(() => typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches);
  useEffect(() => {
    if (typeof matchMedia !== "function") return;
    const q = matchMedia("(prefers-reduced-motion: reduce)");
    const on = () => setReduced(q.matches);
    q.addEventListener?.("change", on);
    return () => q.removeEventListener?.("change", on);
  }, []);
  return level === "off" || reduced;
}

/** Card-size variant of an uploaded artist photo (the server stores both). */
export function cardImage(url: string) {
  return url.replace(/\.jpg$/, "-1200.jpg");
}

/** Full-bleed photo slides behind the artist hero. */
export function HeroCarousel({ images: photos, name }: { images: string[]; name: string }) {
  // Kept on this computer by the app; each appears once it is ready.
  const images = useLocalImages(photos);
  const calm = useCalm();
  const [index, setIndex] = useState(0);
  const [paused, setPaused] = useState(false);
  const count = images.length;
  const go = useCallback((step: number) => setIndex((i) => (i + step + count) % count), [count]);
  useEffect(() => {
    if (calm || paused || count < 2) return;
    const timer = window.setTimeout(() => go(1), SLIDE_MS);
    return () => window.clearTimeout(timer);
  }, [index, calm, paused, count, go]);
  // Preload the next photo so the crossfade never shows a blank frame.
  useEffect(() => {
    if (count > 1) new Image().src = images[(index + 1) % count];
  }, [index, images, count]);
  if (!count) return null;
  const zoomIn = index % 2 === 0;
  return (
    <>
    <div className="artist-carousel" aria-roledescription="carousel" aria-label={`${name} ${t("photos")}`}>
      <AnimatePresence initial={false}>
        <motion.img
          key={images[index]}
          src={images[index]}
          alt=""
          className="artist-carousel-image"
          initial={{ opacity: 0, scale: calm ? 1 : zoomIn ? 1.0 : 1.12 }}
          animate={{
            opacity: 1,
            scale: calm ? 1 : zoomIn ? 1.12 : 1.0,
            x: calm ? 0 : zoomIn ? "-1.5%" : "1.5%",
            transition: { opacity: { duration: 1.2, ease: "easeOut" }, scale: { duration: (SLIDE_MS + 1200) / 1000, ease: "linear" }, x: { duration: (SLIDE_MS + 1200) / 1000, ease: "linear" } },
          }}
          exit={{ opacity: 0, transition: { duration: 1.2, ease: "easeIn" } }}
          draggable={false}
        />
      </AnimatePresence>
    </div>
      {/* Outside the photo layer so the hero's darkening overlay never covers them. */}
      {count > 1 && (
        <div className="artist-carousel-controls" onMouseEnter={() => setPaused(true)} onMouseLeave={() => setPaused(false)}>
          <button type="button" className="icon-button" aria-label={t("Previous photo")} onClick={() => go(-1)}><ChevronLeft size={18} /></button>
          <span className="artist-carousel-dots">
            {images.map((src, i) => (
              <button
                key={src}
                type="button"
                aria-label={`${t("Photo")} ${i + 1}`}
                aria-current={i === index}
                className={i === index ? "is-active" : ""}
                onClick={() => setIndex(i)}
              >
                {i === index && !calm && !paused && <motion.i key={index} initial={{ scaleX: 0 }} animate={{ scaleX: 1 }} transition={{ duration: SLIDE_MS / 1000, ease: "linear" }} />}
              </button>
            ))}
          </span>
          <button type="button" className="icon-button" aria-label={t("Next photo")} onClick={() => go(1)}><ChevronRight size={18} /></button>
        </div>
      )}
    </>
  );
}

/** Radar of the instrument mix, drawn from the centre outwards. */
export function DnaRadar({ mix, palette }: { mix: [string, number][]; palette: string[] }) {
  const calm = useCalm();
  const axes = mix.slice(0, 7);
  const size = 260;
  const c = size / 2;
  const r = c - 46;
  const max = Math.max(...axes.map((a) => a[1]), 1);
  const point = (i: number, v: number) => {
    const angle = (Math.PI * 2 * i) / axes.length - Math.PI / 2;
    return [c + Math.cos(angle) * r * v, c + Math.sin(angle) * r * v] as const;
  };
  if (axes.length < 3) return null;
  const shape = axes.map(([, n], i) => point(i, 0.12 + 0.88 * (n / max)).join(",")).join(" ");
  return (
    <svg className="artist-radar" viewBox={`0 0 ${size} ${size}`} role="img" aria-label={t("Instrument mix")}>
      <defs>
        <linearGradient id="radar-fill" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stopColor={palette[0]} stopOpacity="0.55" />
          <stop offset="1" stopColor={palette[1] ?? palette[0]} stopOpacity="0.25" />
        </linearGradient>
      </defs>
      {[0.25, 0.5, 0.75, 1].map((ring) => (
        <polygon key={ring} className="artist-radar-ring" points={axes.map((_, i) => point(i, ring).join(",")).join(" ")} />
      ))}
      {axes.map(([name], i) => {
        const [x, y] = point(i, 1);
        const [lx, ly] = point(i, 1.2);
        return (
          <g key={name}>
            <line className="artist-radar-axis" x1={c} y1={c} x2={x} y2={y} />
            <text x={lx} y={ly} textAnchor={Math.abs(lx - c) < 8 ? "middle" : lx > c ? "start" : "end"} dominantBaseline="middle">{t(name)}</text>
          </g>
        );
      })}
      <motion.polygon
        points={shape}
        fill="url(#radar-fill)"
        stroke={palette[0]}
        strokeWidth={2}
        style={{ transformOrigin: `${c}px ${c}px` }}
        initial={calm ? false : { scale: 0, opacity: 0 }}
        whileInView={{ scale: 1, opacity: 1 }}
        viewport={{ once: true }}
        transition={{ type: "spring", stiffness: 70, damping: 14 }}
      />
    </svg>
  );
}

export type MatchedPack = { id: string; title: string; match: number; sounds: number; coverAssetId?: string; color?: string };

/** Horizontal snap rail of packs, each with its computed style match. */
export function PackRail({ packs, onOpen, renderArt }: { packs: MatchedPack[]; onOpen: (id: string) => void; renderArt: (p: MatchedPack) => React.ReactNode }) {
  const rail = useRef<HTMLDivElement>(null);
  const scroll = (dir: number) => rail.current?.scrollBy({ left: dir * rail.current.clientWidth * 0.8, behavior: "smooth" });
  if (!packs.length) return null;
  return (
    <div className="artist-rail-wrap">
      <button type="button" className="icon-button artist-rail-arrow is-left" aria-label={t("Scroll left")} onClick={() => scroll(-1)}><ChevronLeft size={18} /></button>
      <div className="artist-rail" ref={rail}>
        {packs.map((p, i) => (
          <motion.div key={p.id} className="artist-rail-item" initial={{ opacity: 0, x: 24 }} whileInView={{ opacity: 1, x: 0 }} viewport={{ once: true }} transition={{ delay: Math.min(i, 8) * 0.05 }}>
            <TiltedCard className="artist-rail-card" rotateAmplitude={8}>
              <button type="button" onClick={() => onOpen(p.id)}>
                {renderArt(p)}
                <span className="artist-rail-text">
                  <strong>{p.title}</strong>
                  <small>{p.sounds} {t("sounds")}</small>
                </span>
                <em className="artist-rail-match" title={t("Ranked by how close the pack sounds to the reference sounds (audio analysis)")}>#{i + 1} {t("closest")}</em>
              </button>
            </TiltedCard>
          </motion.div>
        ))}
      </div>
      <button type="button" className="icon-button artist-rail-arrow is-right" aria-label={t("Scroll right")} onClick={() => scroll(1)}><ChevronRight size={18} /></button>
    </div>
  );
}

export type ShowcaseItem = { slug: string; name: string; tagline: string; genres: string[]; palette: string[]; image?: string; coverId?: string; kind: string };

/** Full-width featured slider on the artists index, with pointer parallax. */
export function ArtistShowcase({ items, onOpen }: { items: ShowcaseItem[]; onOpen: (slug: string) => void }) {
  const calm = useCalm();
  const [index, setIndex] = useState(0);
  const [tilt, setTilt] = useState({ x: 0, y: 0 });
  const [paused, setPaused] = useState(false);
  const count = items.length;
  useEffect(() => {
    if (calm || paused || count < 2) return;
    const timer = window.setTimeout(() => setIndex((i) => (i + 1) % count), SLIDE_MS);
    return () => window.clearTimeout(timer);
  }, [index, calm, paused, count]);
  const item = items[index];
  const palette = useMemo(() => (item?.palette.length ? item.palette : ["#FFB23F", "#7CF0D6", "#8B7BFF"]), [item]);
  if (!item) return null;
  return (
    <section
      className="artist-showcase"
      style={{ "--a1": palette[0], "--a2": palette[1] ?? palette[0], "--a3": palette[2] ?? palette[0] } as React.CSSProperties}
      onMouseEnter={() => setPaused(true)}
      onMouseLeave={() => { setPaused(false); setTilt({ x: 0, y: 0 }); }}
      onMouseMove={(e) => {
        if (calm) return;
        const r = e.currentTarget.getBoundingClientRect();
        setTilt({ x: (e.clientX - r.left) / r.width - 0.5, y: (e.clientY - r.top) / r.height - 0.5 });
      }}
    >
      <AnimatePresence initial={false} mode="popLayout">
        <motion.div
          key={item.slug}
          className="artist-showcase-slide"
          initial={{ opacity: 0, x: calm ? 0 : 80 }}
          animate={{ opacity: 1, x: 0 }}
          exit={{ opacity: 0, x: calm ? 0 : -80 }}
          transition={{ duration: 0.8, ease: [0.2, 0.8, 0.2, 1] }}
        >
          <motion.div className="artist-showcase-art" animate={{ x: tilt.x * -28, y: tilt.y * -18, scale: calm ? 1 : 1.08 }} transition={{ type: "spring", stiffness: 60, damping: 18 }}>
            <ShowcaseArt url={item.image} coverId={item.coverId} />
          </motion.div>
          <motion.div className="artist-showcase-text" animate={{ x: tilt.x * 14, y: tilt.y * 8 }} transition={{ type: "spring", stiffness: 60, damping: 18 }}>
            <small>{t(item.kind === "official" ? "Featured artist" : "Featured collection")}{item.genres.length ? ` · ${item.genres.slice(0, 3).join(" · ")}` : ""}</small>
            <h2>{item.name}</h2>
            {item.tagline && <p>{item.tagline}</p>}
            <button type="button" className="button primary" onClick={() => onOpen(item.slug)}>{t("Explore")}</button>
          </motion.div>
        </motion.div>
      </AnimatePresence>
      {count > 1 && (
        <div className="artist-showcase-nav">
          {items.map((it, i) => (
            <button key={it.slug} type="button" className={i === index ? "is-active" : ""} aria-current={i === index} onClick={() => setIndex(i)}>
              <span>{String(i + 1).padStart(2, "0")}</span>{it.name}
            </button>
          ))}
        </div>
      )}
    </section>
  );
}

/** A pack cover for pages without a photo of the artist. */
function useCover(id?: string) {
  const [cover, setCover] = useState<{ id: string; url: string } | null>(null);
  useEffect(() => {
    if (!id) return;
    let active = true;
    fetchCover(id).then((url) => active && setCover({ id, url }), () => {});
    return () => { active = false; };
  }, [id]);
  return cover && cover.id === id ? cover.url : undefined;
}

/** The artist's photo, else a cover from their packs; the art placeholder until then. */
export function ShowcaseArt({ url, coverId }: { url?: string; coverId?: string }) {
  const photo = useLocalImage(url);
  const cover = useCover(url ? undefined : coverId);
  const src = photo ?? cover;
  return src ? <img src={src} alt="" draggable={false} /> : <span className="artist-card-art" aria-hidden="true" />;
}
