/** Sounds under an answer: each plays, drags into a DAW and opens the same menu as in the library. */
import { ArrowRight, GripVertical, LoaderCircle, Pause, Play } from "lucide-react";
import { PackArt } from "../../components/ui/Waveform";
import { useSamplePlayback } from "../../hooks/playback";
import type { Workspace } from "../../hooks/useWorkspace";
import { t } from "../../lib/i18n";
import { setAiResult } from "../../lib/search/aiSearch";
import type { Sample } from "../../lib/types";
import { tempoLabel } from "../../pages/library/matchState";
import { SoundActions, type Delivery } from "../shell/SoundActions";
import { filterLabels, searchQuery, type Found } from "./chat";

export interface SoundProps {
  w: Workspace;
  delivery: Pick<Delivery, "prepare" | "drag">;
  onDetails: (sample: Sample) => void;
}

const titleOf = (found: Found) => found.title || filterLabels(found.filters).join(", ");

/** The same search in the library, where all its results are. */
export function showInLibrary(w: Workspace, found: Found) {
  w.navigate("library");
  w.searchFor(found.filters.text);
  w.setQuery((q) => ({ ...q, ...searchQuery(found.filters), offset: 0 }));
  setAiResult({ sentence: titleOf(found), filters: found.filters, removed: [] });
}

export function Results({ found, w, delivery, onDetails }: SoundProps & { found: Found }) {
  const labels = filterLabels(found.filters);
  const title = titleOf(found);
  return (
    <section className="assistant-found" aria-label={title}>
      <h3>{title}</h3>
      {labels.length > 0 && <p className="assistant-filters">{labels.join(", ")}</p>}
      {found.wider && <p className="assistant-note">{t("Nothing matched everything, so the search was widened.")}</p>}
      {found.samples.length ? (
        <>
          <ul>{found.samples.map((s) => <SoundLine key={s.id} s={s} w={w} delivery={delivery} onDetails={onDetails} />)}</ul>
          {labels.length > 0 && <button type="button" className="assistant-all" onClick={() => showInLibrary(w, found)}>{t("Show in the library")} ({found.total.toLocaleString()})<ArrowRight size={14} /></button>}
        </>
      ) : <p className="assistant-note">{t("Your library has no sound like this yet.")}</p>}
    </section>
  );
}

function SoundLine({ s, w, delivery, onDetails }: SoundProps & { s: Sample }) {
  const audio = useSamplePlayback(s.id);
  const meta = [s.bpm ? tempoLabel(s.bpm) : "", s.key ?? ""].filter(Boolean).join("  ");
  return (
    <li className={audio.playing ? "is-playing" : ""}>
      <button type="button" className="assistant-play" onClick={() => void w.toggle(s)} aria-label={`${t(audio.playing ? "Pause" : "Preview")}: ${s.name}`}>
        <PackArt small name={s.pack} color={s.color} coverAssetId={s.coverAssetId} />
        <span>{w.busy === s.id ? <LoaderCircle size={15} className="spin" /> : audio.playing ? <Pause size={15} fill="currentColor" /> : <Play size={15} fill="currentColor" />}</span>
      </button>
      <span className="assistant-sound">
        <strong title={s.name}>{s.name}</strong>
        <small>{meta || s.pack}</small>
      </span>
      <button type="button" className="drag-handle" aria-label={`${t("Drag into your DAW")}: ${s.name}`} title={t("Drag into your DAW")} aria-describedby="drag-help"
        onClick={(e) => { if (e.detail === 0) void delivery.prepare(s); }}
        onPointerDown={(e) => {
          if (e.button !== 0) return;
          e.preventDefault();
          void delivery.drag(s);
        }}>
        <GripVertical size={17} />
      </button>
      <SoundActions sample={s} workspace={w} delivery={delivery} onDetails={onDetails} />
    </li>
  );
}
