import { useState } from "react";
import { LoaderCircle, Sparkles, X } from "lucide-react";
import { t } from "../../lib/i18n";
import type { Workspace } from "../../hooks/useWorkspace";
import type { Query } from "../../lib/types";
import { askAi, chips, clearChip, looksLikeSentence, setAiResult, toQuery, useAiResult, type AiChip, type AiFilters } from "../../lib/search/aiSearch";

/** Turns a typed sentence into catalog filters with the server's AI; plain search keeps working when it can't. */
export function useAiSearch(w: Workspace) {
  const [busy, setBusy] = useState(false);
  const run = async () => {
    const sentence = w.search.trim();
    if (busy || !looksLikeSentence(sentence)) return;
    setBusy(true);
    try {
      const filters = await askAi(sentence);
      if (!chips(filters).length) {
        w.notify(t("AI found no filters in that sentence, so it is searched as typed."));
        return;
      }
      setAiResult({ sentence, filters, removed: [] });
      w.searchFor(filters.text);
      w.setQuery((q) => ({ ...q, ...toQuery(filters), offset: 0 }));
    } catch {
      // AI turned off, over its daily limit or unreachable: the sentence still searches as typed.
      w.notify(t("AI search is not available right now, so the sentence is searched as typed."));
    } finally {
      setBusy(false);
    }
  };
  return { run, busy, ready: looksLikeSentence(w.search) };
}

export function AiSearchButton({ run, busy, ready }: ReturnType<typeof useAiSearch>) {
  if (!ready && !busy) return null;
  return (
    <button type="button" className="ai-search-button" onClick={() => void run()} disabled={busy}
      aria-label={t("Search with AI")} title={t("Search with AI (Enter)")}>
      {busy ? <LoaderCircle size={14} className="spin" /> : <Sparkles size={14} />}
      <span>AI</span>
    </button>
  );
}

/** Whether a chip's filter is still the one the AI set (the user may have changed it since). */
function stillApplied(id: AiChip["id"], f: AiFilters, q: Query) {
  const want = toQuery(f);
  switch (id) {
    case "genre":
      return q.genre === want.genre;
    case "instrument":
      return q.instrument === want.instrument;
    case "types":
      return JSON.stringify(q.types ?? []) === JSON.stringify(want.types ?? []);
    case "bpm":
      return q.bpmMin === want.bpmMin && q.bpmMax === want.bpmMax;
    case "key":
      return q.keyRoot === want.keyRoot && q.keyMode === want.keyMode;
  }
}

/** The filters the AI understood, each removable. */
export function AiSearchChips({ w }: { w: Workspace }) {
  const result = useAiResult();
  if (!result) return null;
  const shown = chips(result.filters).filter((c) => stillApplied(c.id, result.filters, w.query));
  if (!shown.length) return null;
  return (
    <div className="ai-chips" role="status" aria-label={t("Filters from AI search")}>
      <span className="ai-badge" title={t("Made by AI")}><Sparkles size={11} />AI</span>
      <span className="ai-chips-sentence">“{result.sentence}”</span>
      {shown.map((chip) => (
        <button key={chip.id} type="button" className="ai-chip"
          onClick={() => w.setQuery((q) => ({ ...q, ...clearChip(chip.id), offset: 0 }))}
          aria-label={`${t("Remove filter")} ${chip.label}`}>
          {chip.label}<X size={11} />
        </button>
      ))}
      <button type="button" className="text-button" onClick={() => {
        w.setQuery((q) => ({ ...q, ...shown.reduce((all, c) => ({ ...all, ...clearChip(c.id) }), {}), offset: 0 }));
        setAiResult(null);
      }}>{t("Clear AI filters")}</button>
    </div>
  );
}

/** A small mark for text the AI wrote. */
export function AiBadge({ label = "AI", title = "Made by AI" }: { label?: string; title?: string }) {
  return <span className="ai-badge" title={t(title)} aria-label={t(title)}><Sparkles size={11} />{label}</span>;
}
