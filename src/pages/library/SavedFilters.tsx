import { useState } from "react";
import { Bookmark, BookmarkPlus, X } from "lucide-react";
import { t } from "../../lib/i18n";
import type { Query } from "../../lib/types";

const KEY = "r9.savedFilters.v1";
const FILTER_FIELDS = ["instrument", "genre", "kind", "keyRoot", "keyMode", "bpmMin", "bpmMax", "tag", "categoryId", "downloaded"] as const;

export type SavedFilter = { name: string; search: string; filters: Partial<Query> };

function load(): SavedFilter[] {
  try {
    const parsed = JSON.parse(localStorage.getItem(KEY) ?? "[]");
    return Array.isArray(parsed) ? parsed.slice(0, 30) : [];
  } catch {
    return [];
  }
}

function persist(list: SavedFilter[]) {
  try {
    localStorage.setItem(KEY, JSON.stringify(list));
  } catch {
    /* storage unavailable */
  }
}

export function activeFilters(query: Partial<Query>): Partial<Query> {
  return Object.fromEntries(FILTER_FIELDS.filter((f) => query[f] !== undefined && query[f] !== false).map((f) => [f, query[f]])) as Partial<Query>;
}

/** Save the current search + filters as a named smart collection and re-apply it in one click. */
export function SavedFilters({
  query,
  search,
  apply,
}: {
  query: Partial<Query>;
  search: string;
  apply: (saved: SavedFilter) => void;
}) {
  const [list, setList] = useState<SavedFilter[]>(load);
  const [naming, setNaming] = useState(false);
  const [name, setName] = useState("");
  const current = activeFilters(query);
  const canSave = Object.keys(current).length > 0 || (search ?? "").trim().length > 0;

  const save = () => {
    const label = name.trim();
    if (!label) return;
    const next = [{ name: label.slice(0, 40), search: search ?? "", filters: current }, ...list.filter((s) => s.name !== label)].slice(0, 30);
    setList(next);
    persist(next);
    setNaming(false);
    setName("");
  };

  if (!list.length && !canSave) return null;
  return (
    <div className="saved-filters" aria-label={t("Saved filters")}>
      {list.map((saved) => (
        <span key={saved.name} className="saved-filter">
          <button type="button" onClick={() => apply(saved)} title={t("Apply saved filters")}>
            <Bookmark size={13} />
            {saved.name}
          </button>
          <button
            type="button"
            className="saved-filter-remove"
            aria-label={`${t("Remove")} ${saved.name}`}
            onClick={() => {
              const next = list.filter((s) => s.name !== saved.name);
              setList(next);
              persist(next);
            }}
          >
            <X size={11} />
          </button>
        </span>
      ))}
      {canSave && !naming && (
        <button type="button" className="saved-filter-add" onClick={() => setNaming(true)}>
          <BookmarkPlus size={13} />
          {t("Save filters")}
        </button>
      )}
      {naming && (
        <form
          className="saved-filter-form"
          onSubmit={(e) => {
            e.preventDefault();
            save();
          }}
        >
          <input
            autoFocus
            value={name}
            maxLength={40}
            placeholder={t("Name, e.g. My trap kit")}
            aria-label={t("Saved filter name")}
            onChange={(e) => setName(e.target.value)}
            onKeyDown={(e) => e.key === "Escape" && setNaming(false)}
          />
          <button type="submit" className="button primary" disabled={!name.trim()}>{t("Save")}</button>
        </form>
      )}
    </div>
  );
}
