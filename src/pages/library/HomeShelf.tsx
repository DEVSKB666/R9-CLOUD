import { ChevronLeft, ChevronRight } from "lucide-react";
import { useCallback, useEffect, useRef, useState, type CSSProperties } from "react";
import { BlurText, CountUp } from "../../components/reactbits";
import { IconButton } from "../../components/ui/Primitives";
import { PackArt } from "../../components/ui/Waveform";
import type { Workspace } from "../../hooks/useWorkspace";
import { t } from "../../lib/i18n";
import "./home.css";

/** The top of the library: how many sounds there are, beside a shelf of pack covers. */
export function HomeShelf({ w }: { w: Workspace }) {
  const shelf = useRef<HTMLDivElement>(null);
  const [more, setMore] = useState({ left: false, right: false });
  const measure = useCallback(() => {
    const el = shelf.current;
    if (!el) return;
    const next = { left: el.scrollLeft > 4, right: el.scrollLeft + el.clientWidth < el.scrollWidth - 4 };
    setMore((now) => (now.left === next.left && now.right === next.right ? now : next));
  }, []);
  useEffect(() => {
    measure();
    window.addEventListener("resize", measure);
    return () => window.removeEventListener("resize", measure);
  }, [measure, w.packs.length]);
  const slide = (way: number) =>
    shelf.current?.scrollBy({ left: way * shelf.current.clientWidth * 0.8, behavior: "smooth" });

  return (
    <section className="home-shelf" aria-label={t("Your sample packs")}>
      <div className="home-intro">
        <BlurText text={t("Your sounds")} className="page-title" />
        <p><CountUp to={w.total} duration={0.9} /> <span>{t("sounds")}</span></p>
        <button className="text-button" onClick={() => w.navigate("packs")}>
          {t("View all packs")}
          <ChevronRight size={14} />
        </button>
      </div>
      <div className="home-rail" data-left={more.left} data-right={more.right}>
        <div className="home-covers" ref={shelf} onScroll={measure}>
          {w.packs.slice(0, 16).map((pack, i) => (
            <button
              key={pack.id}
              className="home-cover"
              style={{ "--i": Math.min(i, 8) } as CSSProperties}
              onClick={() => w.openPack(pack.id)}
              title={pack.name}
            >
              <PackArt name={pack.name} color={pack.color} coverAssetId={pack.coverAssetId} />
              <strong>{pack.name}</strong>
              <small>{pack.count.toLocaleString()} {t("sounds")}</small>
            </button>
          ))}
        </div>
        {more.left && (
          <IconButton className="home-slide is-left" label="Previous packs" onClick={() => slide(-1)}><ChevronLeft size={18} /></IconButton>
        )}
        {more.right && (
          <IconButton className="home-slide is-right" label="More packs" onClick={() => slide(1)}><ChevronRight size={18} /></IconButton>
        )}
      </div>
    </section>
  );
}
