import { useMemo, useState } from "react";
import { FolderOpen, Play, Search, Trash2 } from "lucide-react";
import { t } from "../../lib/i18n";
import { SplitPrism, StemGlyph } from "../../components/art";
import type { HistoryItem } from "./useStems";

export const STEM_COLORS: Record<string, string> = {
  drums: "#ffb23f",
  bass: "#a79bff",
  instruments: "#7cf0d6",
  vocals: "#ff8fc7",
  residual: "#8f89b3",
};
export const STEM_LABELS: Record<string, string> = {
  drums: "Drums",
  bass: "Bass",
  instruments: "Instruments",
  vocals: "Vocals",
  residual: "Everything else",
};

function clock(seconds?: number | null) {
  if (!seconds || !Number.isFinite(seconds)) return "";
  const m = Math.floor(seconds / 60);
  const s = Math.floor(seconds % 60);
  return `${m}:${s.toString().padStart(2, "0")}`;
}

/** Every stem's peaks as a thin mirrored band, stacked like the console lanes. */
function ThumbStack({ item }: { item: HistoryItem }) {
  const names = item.names?.length ? item.names : [];
  const rows = names.length || 4;
  const height = 96;
  const band = height / rows;
  return (
    <svg className="stems-card-thumb" viewBox={`0 0 128 ${height}`} preserveAspectRatio="none" aria-hidden="true">
      {(names.length ? names : ["drums", "bass", "instruments", "vocals"]).map((name, row) => {
        const peaks = item.thumbs?.[name] ?? [];
        const mid = band * row + band / 2;
        const amp = band * 0.42;
        const step = peaks.length ? 128 / peaks.length : 0;
        return (
          <g key={name} fill={STEM_COLORS[name] ?? STEM_COLORS.residual}>
            {peaks.length ? (
              peaks.map((v, i) => {
                const h = Math.max(0.6, v * amp * 2);
                return <rect key={i} x={i * step + 0.3} y={mid - h / 2} width={Math.max(0.8, step - 0.7)} height={h} rx={0.4} />;
              })
            ) : (
              <rect x={0} y={mid - 0.4} width={128} height={0.8} opacity={0.5} />
            )}
          </g>
        );
      })}
    </svg>
  );
}

export function StemsHistory({
  items,
  current,
  busy,
  onOpen,
  onReveal,
  onDelete,
  onStart,
}: {
  items: HistoryItem[];
  current?: string;
  busy: boolean;
  onOpen: (folder: string) => void;
  onReveal: (folder: string) => void;
  onDelete: (folder: string) => Promise<void>;
  onStart: () => void;
}) {
  const [query, setQuery] = useState("");
  const [confirming, setConfirming] = useState<string | null>(null);
  const shown = useMemo(() => {
    const q = query.trim().toLowerCase();
    return q ? items.filter((i) => i.title.toLowerCase().includes(q)) : items;
  }, [items, query]);

  if (!items.length)
    return (
      <div className="stems-history-empty">
        <SplitPrism size={300} />
        <h2>{t("No splits yet")}</h2>
        <p>{t("Songs you split appear here, with every stem ready to play, drag or export.")}</p>
        <button className="button primary" onClick={onStart}>
          {t("Split a song")}
        </button>
      </div>
    );

  return (
    <section className="stems-history-view" aria-label={t("History")}>
      <div className="stems-history-tools">
        <label className="stems-search">
          <Search size={15} />
          <input
            type="search"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder={t("Find a song")}
            aria-label={t("Find a song")}
          />
        </label>
        <span className="stems-history-count">
          {shown.length} / {items.length} {t("songs")}
        </span>
      </div>
      {shown.length === 0 ? (
        <p className="stems-history-none">{t("No songs match your search.")}</p>
      ) : (
        <ul className="stems-cards">
          {shown.map((item) => {
            const date = item.created ? new Date(item.created).toLocaleDateString() : "";
            const asking = confirming === item.folder;
            return (
              <li key={item.folder} className={`stems-card ${current === item.folder ? "is-current" : ""}`}>
                <button
                  className="stems-card-open"
                  onClick={() => onOpen(item.folder)}
                  disabled={busy}
                  aria-label={`${t("Open")} ${item.title}`}
                >
                  <ThumbStack item={item} />
                  <span className="stems-card-play" aria-hidden="true">
                    <Play size={18} />
                  </span>
                </button>
                <div className="stems-card-info">
                  <strong title={item.title}>{item.title}</strong>
                  <div className="stems-card-meta">
                    {date && <span>{date}</span>}
                    {item.duration ? <span>{clock(item.duration)}</span> : null}
                    {item.hq && <span className="stems-badge">HQ</span>}
                  </div>
                  <ul className="stems-card-stems" aria-label={t("Stems")}>
                    {(item.names ?? []).map((name) => (
                      <li
                        key={name}
                        title={t(STEM_LABELS[name] ?? name)}
                        style={{ color: STEM_COLORS[name] ?? STEM_COLORS.residual }}
                      >
                        <StemGlyph stem={name} size={15} />
                        <span className="sr-only">{t(STEM_LABELS[name] ?? name)}</span>
                      </li>
                    ))}
                  </ul>
                </div>
                {asking ? (
                  <div className="stems-card-confirm" role="group" aria-label={t("Delete these stems?")}>
                    <span>{t("Delete these stems?")}</span>
                    <button className="button secondary" onClick={() => setConfirming(null)} autoFocus>
                      {t("Keep")}
                    </button>
                    <button
                      className="button danger"
                      onClick={() => {
                        setConfirming(null);
                        void onDelete(item.folder);
                      }}
                    >
                      {t("Delete stems")}
                    </button>
                  </div>
                ) : (
                  <div className="stems-card-actions">
                    <button className="button primary" onClick={() => onOpen(item.folder)} disabled={busy}>
                      {t("Open")}
                    </button>
                    <button
                      className="stems-icon"
                      onClick={() => onReveal(item.folder)}
                      aria-label={`${t("Show in folder")}: ${item.title}`}
                      title={t("Show in folder")}
                    >
                      <FolderOpen size={15} />
                    </button>
                    <button
                      className="stems-icon is-danger"
                      onClick={() => setConfirming(item.folder)}
                      aria-label={`${t("Delete")}: ${item.title}`}
                      title={t("Delete")}
                      disabled={busy}
                    >
                      <Trash2 size={15} />
                    </button>
                  </div>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}
