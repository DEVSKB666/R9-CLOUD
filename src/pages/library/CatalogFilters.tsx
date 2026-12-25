import { SavedFilters } from "./SavedFilters";
import { useEffect, useState } from "react";
import { CheckCircle2, ChevronDown, Disc3, Drum, Gauge, Minus, Music2, Repeat, X } from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { call } from "../../lib/api";
import { t } from "../../lib/i18n";
import type { Workspace } from "../../hooks/useWorkspace";
import type { Query } from "../../lib/types";
import { GlassPopover } from "../../components/ui/Primitives";
import { parseSmartQuery } from "../../lib/search/smartQuery";
import { typeLabel } from "../../lib/search/soundTypes";
import { InstrumentShelf } from "./InstrumentShelf";
type Counted = { value: string; count: number };
/** Splice-style facets from `library_facets`, counted over the current results. */
export type SmartFacets = {
  total: number;
  instruments: (Counted & { types: Counted[] })[];
  genres: Counted[];
  chips: (Counted & { state: "" | "include" | "exclude" })[];
};
type Facets = { instruments: string[]; genres: string[]; tags: string[]; counts?: Record<string, Record<string, number>>; smart?: SmartFacets };
export function CatalogFilters({ w, instruments = false }: { w: Workspace; instruments?: boolean }) {
  const [open, setOpen] = useState("");
  const [facets, setFacets] = useState<Facets>({
    instruments: [],
    genres: [],
    tags: [],
  });
  // The same query the result list uses, so every count matches what a click returns.
  const smartText = parseSmartQuery(w.search);
  const facetQuery = JSON.stringify({
    ...smartText.filters,
    ...Object.fromEntries(Object.entries(w.query).filter(([k, v]) => v !== undefined && k !== "offset" && k !== "limit")),
    types: [...new Set([...(smartText.filters.types ?? []), ...(w.query.types ?? [])])],
    text: smartText.text,
    pack: w.pack,
    hideDemo: w.preferences?.showDemoSounds === false,
    favorites: w.page === "favorites",
  });
  useEffect(() => {
    let active = true;
    let timer = 0;
    // A busy library (first sync, classification) can fail a read: try again
    // a few times so the sound types do not stay empty until the next change.
    const load = (attempt: number) => void call<Facets>("library_facets", { query: JSON.parse(facetQuery) })
      .then((v) => {
        if (
          active &&
          v &&
          (v.smart || (Array.isArray(v.instruments) && Array.isArray(v.genres) && Array.isArray(v.tags)))
        )
          setFacets({ ...v, instruments: v.instruments ?? [], genres: v.genres ?? [], tags: v.tags ?? [] });
      })
      .catch(() => {
        if (active && attempt < 3) timer = window.setTimeout(() => load(attempt + 1), 2000 * (attempt + 1));
      });
    timer = window.setTimeout(() => load(0), 60);
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [w.stats.samples, w.catalogRevision, facetQuery]);
  const smart = facets.smart;
  const types = w.query.types ?? [];
  const excluded = w.query.excludeTypes ?? [];
  // A plain click switches to that type, which is what its count promises.
  // With ⌘/Ctrl it is added: only sounds that are both remain.
  const toggleType = (value: string, exclude = false, add = false) => {
    const inc = types.filter((t) => t !== value);
    const exc = excluded.filter((t) => t !== value);
    const wasInc = types.includes(value);
    const wasExc = excluded.includes(value);
    if (exclude) patch({ types: inc, excludeTypes: wasExc ? exc : [...exc, value] });
    else patch({ types: wasInc || wasExc ? inc : add ? [...inc, value] : [value], excludeTypes: exc });
  };
  const patch = (value: Partial<Query>) =>
    w.setQuery((q) => ({ ...q, ...value, offset: 0 }));
  const filterIcons: Record<string, LucideIcon> = {
    instrument: Drum,
    genre: Disc3,
    key: Music2,
    bpm: Gauge,
    kind: Repeat,
  };
  const menu = (
    id: string,
    label: string,
    active: boolean,
    body: React.ReactNode,
  ) => {
    const Icon = filterIcons[id];
    return (
    <GlassPopover
      key={id}
      label={label}
      open={open === id}
      // A menu that is closing must not close the one opened in its place.
      onOpenChange={(value) => setOpen((now) => (value ? id : now === id ? "" : now))}
      className="catalog-filter-popover"
      trigger={
        <button
          className={`catalog-filter ${active ? "active" : ""}`}
          aria-label={t(label)}
        >
          {Icon && <Icon size={15} className="catalog-filter-lead" aria-hidden="true" />}
          {t(label)}
          <ChevronDown size={14} className="catalog-filter-caret" />
        </button>
      }
    >
      {body}
    </GlassPopover>
    );
  };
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
  for (const type of w.query.types ?? [])
    chips.push({ label: typeLabel(type), clear: { types: (w.query.types ?? []).filter((x) => x !== type) } });
  for (const type of w.query.excludeTypes ?? [])
    chips.push({ label: `− ${typeLabel(type)}`, clear: { excludeTypes: (w.query.excludeTypes ?? []).filter((x) => x !== type) } });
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
      {instruments && (
        <InstrumentShelf
          counts={smart ? Object.fromEntries(smart.instruments.map((i) => [i.value, i.count])) : null}
          value={w.query.instrument}
          onPick={(instrument) => patch({ instrument })}
        />
      )}
      <div className="catalog-filter-bar" aria-label={t("Search filters")}>
        <button
          className={`catalog-filter ${w.query.downloaded ? "active" : ""}`}
          aria-pressed={!!w.query.downloaded}
          onClick={() => patch({ downloaded: !w.query.downloaded })}
        >
          <CheckCircle2 size={16} />
          {t("Downloaded")}
        </button>
        {smart ? menu(
          "instrument",
          "Instruments",
          !!w.query.instrument || types.length > 0,
          <div className="filter-options instrument-tree">
            <button aria-pressed={!w.query.instrument && !types.length} onClick={() => { patch({ instrument: undefined, types: [] }); setOpen(""); }}>
              {t("Any")}
            </button>
            {smart.instruments.map((group) => (
              <div key={group.value} className="instrument-group">
                <button
                  aria-pressed={w.query.instrument === group.value && !types.length}
                  onClick={() => { patch({ instrument: group.value, types: [], excludeTypes: [] }); setOpen(""); }}
                >
                  {t(group.value)}
                  <small className="filter-count-badge">{group.count.toLocaleString()}</small>
                </button>
                {group.types.length > 0 && (
                  <div className="instrument-types">
                    {group.types.map((sub) => (
                      <button
                        key={sub.value}
                        aria-pressed={w.query.instrument === group.value && types.includes(sub.value)}
                        onClick={() => { patch({ instrument: group.value, types: [sub.value], excludeTypes: [] }); setOpen(""); }}
                      >
                        {typeLabel(sub.value)}
                        <small className="filter-count-badge">{sub.count.toLocaleString()}</small>
                      </button>
                    ))}
                  </div>
                )}
              </div>
            ))}
          </div>,
        ) : menu(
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
        {smart ? menu(
          "genre",
          "Genres",
          !!w.query.genre,
          <div className="filter-options">
            <button aria-pressed={!w.query.genre} onClick={() => { patch({ genre: undefined }); setOpen(""); }}>{t("Any")}</button>
            {smart.genres.map((g) => (
              <button key={g.value} aria-pressed={w.query.genre === g.value} onClick={() => { patch({ genre: g.value }); setOpen(""); }}>
                {t(g.value)}
                <small className="filter-count-badge">{g.count.toLocaleString()}</small>
              </button>
            ))}
            {smart.genres.length === 0 && <p className="similar-note">{t("No genres detected for these sounds yet")}</p>}
          </div>,
        ) : menu(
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
      {smart ? (
        smart.chips.length > 0 && (
          <div className="catalog-tags tag-cloud" aria-label={t("Sound types")}>
            {smart.chips.map((found) => {
              // The choice shows at once; counts follow when the library answers.
              const chip = { ...found, state: excluded.includes(found.value) ? "exclude" : types.includes(found.value) ? "include" : "" };
              return (
              <span key={chip.value} className={`tag-chip ${chip.state ? `is-${chip.state}` : ""}`}>
                <button
                  aria-pressed={chip.state === "include"}
                  title={t("Click to choose, Ctrl/⌘-click to add, Alt/⌥-click to exclude")}
                  onClick={(e) => toggleType(chip.value, e.altKey, e.metaKey || e.ctrlKey)}
                >
                  {chip.state === "exclude" && <Minus size={12} aria-hidden="true" />}
                  {typeLabel(chip.value)}
                  {chip.state !== "exclude" && <small>{chip.count.toLocaleString()}</small>}
                </button>
                {!chip.state && (
                  <button className="tag-chip-exclude" aria-label={`${t("Exclude")} ${typeLabel(chip.value)}`} onClick={() => toggleType(chip.value, true)}>
                    <Minus size={12} />
                  </button>
                )}
              </span>
              );
            })}
          </div>
        )
      ) : facets.tags.length > 0 && (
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
