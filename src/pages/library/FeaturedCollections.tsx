import { useEffect, useState } from "react";
import { X } from "lucide-react";
import { remote } from "../../lib/api";
import { readCached } from "../../lib/remoteCache";
import { t } from "../../lib/i18n";
import type { Workspace } from "../../hooks/useWorkspace";
import { AiBadge } from "../../app/shell/AiSearch";
import "./featured.css";

export interface FeaturedCollection {
  id: string;
  title: string;
  description: string;
  sampleIds: string[];
  source: string;
}

/** The collection whose sounds the library is showing, for its chip. */
let open: { id: string; title: string } | null = null;

/** Collections the team published, newest first. The last known list shows at once and offline. */
export function useFeatured() {
  const [list, setList] = useState<FeaturedCollection[]>(
    () => readCached<{ collections: FeaturedCollection[] }>("/v1/collections/featured")?.data.collections ?? [],
  );
  useEffect(() => {
    let alive = true;
    Promise.resolve()
      .then(() => remote<{ collections: FeaturedCollection[] }>("GET", "/v1/collections/featured"))
      .then((r) => alive && setList(r?.collections ?? []))
      .catch(() => {
        // Offline or signed out: keep what was shown.
      });
    return () => {
      alive = false;
    };
  }, []);
  return list;
}

export function FeaturedCollections({ w }: { w: Workspace }) {
  const list = useFeatured();
  if (!list.length) return null;
  return (
    <section className="featured-strip" aria-label={t("Featured collections")}>
      <div className="section-caption">
        <h2>{t("Featured collections")}</h2>
      </div>
      <div className="featured-grid">
        {list.slice(0, 4).map((c) => (
          <button
            key={c.id}
            className="featured-card"
            onClick={() => {
              open = { id: c.id, title: c.title };
              w.setQuery((q) => ({ ...q, ids: c.sampleIds.slice(0, 200), offset: 0 }));
            }}
          >
            <strong>
              {c.title} {c.source === "ai" && <AiBadge title="Chosen by AI, checked by the team" />}
            </strong>
            {c.description && <p>{c.description}</p>}
            <span>
              {c.sampleIds.length} {t("sounds")}
            </span>
          </button>
        ))}
      </div>
    </section>
  );
}

/** The chip shown while the library lists one collection. */
export function FeaturedChip({ w }: { w: Workspace }) {
  if (!w.query.ids?.length) return null;
  return (
    <div className="ai-chips" role="status">
      <button
        type="button"
        className="ai-chip"
        aria-label={`${t("Remove filter")} ${open?.title ?? t("Collection")}`}
        onClick={() => {
          open = null;
          w.setQuery((q) => ({ ...q, ids: undefined, offset: 0 }));
        }}
      >
        {open?.title ?? t("Collection")}
        <X size={11} />
      </button>
    </div>
  );
}
