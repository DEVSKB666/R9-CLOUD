import { SavedFilters } from "./SavedFilters";
import { useEffect, useState } from "react";
import { CheckCircle2, ChevronDown, X } from "lucide-react";
import { call } from "../../api";
import { t } from "../../i18n";
import type { Workspace } from "../../hooks/useWorkspace";
import type { Query } from "../../types";
import { GlassPopover } from "./Primitives";
type Facets = { instruments: string[]; genres: string[]; tags: string[]; counts?: Record<string, Record<string, number>> };
export function CatalogFilters({ w }: { w: Workspace }) {
  const [open, setOpen] = useState("");
  const [facets, setFacets] = useState<Facets>({
    instruments: [],
    genres: [],
    tags: [],
  });
  useEffect(() => {
    let active = true;
    void call<Facets>("library_facets")
      .then((v) => {
        if (
          active &&
          v &&
          Array.isArray(v.instruments) &&
          Array.isArray(v.genres) &&
          Array.isArray(v.tags)
        )
          setFacets(v);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [w.stats.samples, w.preferences?.showDemoSounds]);
  const patch = (value: Partial<Query>) =>
    w.setQuery((q) => ({ ...q, ...value, offset: 0 }));
  const menu = (
    id: string,
    label: string,
    active: boolean,
    body: React.ReactNode,
  ) => (
    <GlassPopover
      key={id}
      label={label}
      open={open === id}
      onOpenChange={(value) => setOpen(value ? id : "")}
      className="catalog-filter-popover"
      trigger={
        <button
          className={`catalog-filter ${active ? "active" : ""}`}
          aria-label={t(label)}
        >
          {t(label)}
          <ChevronDown size={14} />
        </button>
      }
    >
      {body}
    </GlassPopover>
  );
  const options = (
    field: "instrument" | "genre" | "kind",
    values: string[],
  ) => (
    <div className="filter-options">
      <button
        aria-pressed={!w.query[field]}
        onClick={() => {
          patch({ [field]: undefined });
          setOpen("");
        }}
      >
        {t("Any")}
      </button>
      {values
        // With counts available, never offer an option that returns nothing.
        .filter((value) => !facets.counts?.[field] || (facets.counts[field][value.toLowerCase()] ?? 0) > 0 || w.query[field] === value)
        .map((value) => (
        <button
          key={value}
          data-count={facets.counts?.[field]?.[value.toLowerCase()] ?? undefined}
          aria-pressed={w.query[field] === value}
          onClick={() => {
            patch({ [field]: value });
            setOpen("");
          }}
        >
          {t(value)}
          {facets.counts?.[field]?.[value.toLowerCase()] !== undefined && (
            <small className="filter-count-badge">{facets.counts[field][value.toLowerCase()].toLocaleString()}</small>
          )}
        </button>
      ))}
    </div>
  );
  const chips: { label: string; clear: Partial<Query> }[] = [];
  for (const field of [
    "instrument",
    "genre",
    "kind",
    "tag",
    "categoryId",
  ] as const)
    if (w.query[field])
      chips.push({ label: t(w.query[field]!), clear: { [field]: undefined } });
  if (w.query.keyRoot || w.query.keyMode || w.query.key)
    chips.push({
      label: [
        w.query.keyRoot,
        w.query.keyMode ? t(w.query.keyMode) : "",
        w.query.key,
      ]
        .filter(Boolean)
        .join(" "),
      clear: { key: undefined, keyRoot: undefined, keyMode: undefined },
    });
  if (w.query.bpmMin || w.query.bpmMax)
    chips.push({
      label: `${w.query.bpmMin ?? "…"}–${w.query.bpmMax ?? "…"} BPM`,
      clear: { bpmMin: undefined, bpmMax: undefined },
    });
  if (w.query.downloaded)
    chips.push({ label: t("Downloaded"), clear: { downloaded: false } });
  return (
    <div className="catalog-filter-area">
      <SavedFilters
        query={w.query}
        search={w.search}
        apply={(saved) => {
          // Replace the current filters with the saved set, then the search text.
          w.setQuery((q) => ({ text: q.text, limit: q.limit, offset: 0, ...saved.filters }));
          w.searchFor(saved.search);
        }}
      />
      <div className="catalog-filter-bar" aria-label={t("Search filters")}>
        <button
          className={`catalog-filter ${w.query.downloaded ? "active" : ""}`}
          aria-pressed={!!w.query.downloaded}
          onClick={() => patch({ downloaded: !w.query.downloaded })}
        >
          <CheckCircle2 size={16} />
          {t("Downloaded")}
        </button>
        {menu(
          "instrument",
          "Instruments",
          !!w.query.instrument,
          options(
            "instrument",
            Array.from(
              new Set([
                ...facets.instruments,
                "Drums",
                "Bass",
                "Synth",
                "Keys",
                "Guitar",
                "Vocals",
                "Percussion",
                "FX",
              ]),
            ),
          ),
        )}
        {menu(
          "genre",
          "Genres",
          !!w.query.genre,
          options(
            "genre",
            Array.from(
              new Set([
                ...facets.genres,
                "House",
                "Techno",
                "Hip Hop",
                "Pop",
                "Ambient",
                "Electronic",
              ]),
            ),
          ),
        )}
        {menu(
          "key",
          "Key",
          !!(w.query.keyRoot || w.query.keyMode || w.query.key),
          <div className="key-filter">
            <span className="form-label">{t("Key center")}</span>
            <div className="note-grid">
              {[
                "C",
                "C#",
                "D",
                "D#",
                "E",
                "F",
                "F#",
                "G",
                "G#",
                "A",
                "A#",
                "B",
              ].map((note) => (
                <button
                  key={note}
                  aria-pressed={w.query.keyRoot === note}
                  onClick={() =>
                    patch({
                      key: undefined,
                      keyRoot: w.query.keyRoot === note ? undefined : note,
                    })
                  }
                >
                  {note}
                </button>
              ))}
            </div>
            <div className="type-segments">
              {["major", "minor"].map((mode) => (
                <button
                  key={mode}
                  aria-pressed={w.query.keyMode === mode}
                  onClick={() =>
                    patch({
                      key: undefined,
                      keyMode: w.query.keyMode === mode ? undefined : mode,
                    })
                  }
                >
                  {t(mode)}
                </button>
              ))}
            </div>
            <button
              className="text-button"
              onClick={() =>
                patch({
                  key: undefined,
                  keyRoot: undefined,
                  keyMode: undefined,
                })
              }
            >
              {t("Any key")}
            </button>
          </div>,
        )}
        {menu(
          "bpm",
          "BPM",
          !!(w.query.bpmMin || w.query.bpmMax),
          <div className="bpm-filter">
            <div className="form-grid">
              {(["bpmMin", "bpmMax"] as const).map((field, i) => (
                <label key={field} className="form-field">
                  {t(i ? "Max BPM" : "Min BPM")}
                  <input
                    type="number"
                    min={30}
                    max={300}
                    value={w.query[field] ?? ""}
                    placeholder={t("Any")}
                    onChange={(e) => {
                      const n = e.target.valueAsNumber;
                      patch({ [field]: Number.isFinite(n) ? n : undefined });
                    }}
                  />
                </label>
              ))}
            </div>
            {w.query.bpmMin &&
            w.query.bpmMax &&
            w.query.bpmMin > w.query.bpmMax ? (
              <p role="status">
                {t("Minimum BPM must not exceed maximum BPM.")}
              </p>
            ) : null}
            <span className="form-label">{t("Exact tempo")}</span>
            <div className="tempo-presets">
              {[80, 100, 120, 128, 140, 174].map((bpm) => (
                <button
                  key={bpm}
                  onClick={() => patch({ bpmMin: bpm, bpmMax: bpm })}
                >
                  {bpm}
                </button>
              ))}
            </div>
            <button
              className="text-button"
              onClick={() => patch({ bpmMin: undefined, bpmMax: undefined })}
            >
              {t("Any tempo")}
            </button>
          </div>,
        )}
        {menu(
          "kind",
          "One-shots & loops",
          !!w.query.kind,
          options("kind", ["Loop", "One-shot"]),
        )}
      </div>
      {facets.tags.length > 0 && (
        <div className="catalog-tags" aria-label={t("Suggested tags")}>
          {facets.tags.slice(0, 12).map((tag) => (
            <button
              key={tag}
              aria-pressed={w.query.tag === tag}
              onClick={() =>
                patch({ tag: w.query.tag === tag ? undefined : tag })
              }
            >
              {tag}
            </button>
          ))}
        </div>
      )}
      {chips.length > 0 && (
        <div className="active-filters" aria-label={t("Active filters")}>
          {chips.map((chip, i) => (
            <button
              key={i}
              onClick={() => patch(chip.clear)}
              aria-label={`${t("Remove filter")}: ${chip.label}`}
            >
              {chip.label}
              <X size={12} />
            </button>
          ))}
          <button
            onClick={() =>
              w.setQuery((q) => ({
                text: q.text,
                offset: 0,
                limit: 100,
                sort: q.sort,
              }))
            }
          >
            {t("Clear filters")}
          </button>
        </div>
      )}
    </div>
  );
}
