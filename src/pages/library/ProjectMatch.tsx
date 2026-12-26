import { useEffect, useRef, useState } from "react";
import { ChevronDown, FolderOpen, Link2, LoaderCircle, RefreshCw } from "lucide-react";
import { GlassPopover, IconButton } from "../../components/ui/Primitives";
import { GlassButton } from "../../components/glassyui/glass-button";
import { Toggle } from "../../components/ui/PageSections";
import { PackArt } from "../../components/ui/Waveform";
import type { Workspace } from "../../hooks/useWorkspace";
import { call } from "../../lib/api";
import { t } from "../../lib/i18n";
import type { Query } from "../../lib/types";
import { NO_MATCH, RANGES, askFl, chooseProject, matchQuery, setOptions, tempoLabel, typeTempo, usable, useProjectMatch, type MatchState, type Project } from "./matchState";
import "./match.css";

/** While the tempo knob turns, the list waits for it to rest. */
const REST_MS = 350;

function sourceText(s: MatchState): string {
  if (s.source === "typed") return t("Typed in");
  if (s.source === "file") return t("From the saved project file");
  if (s.source === "fl" && s.status === "closed") return t("FL Studio is closed, its last tempo is kept");
  if (s.source === "fl") return t(s.live ? "Open in FL Studio now" : "Open in FL Studio, tempo from its last save");
  if (s.status === "connecting") return t("FL Studio is open, but R9 Chords Link does not answer yet");
  return t("FL Studio is not open");
}

/** Keeps the list on the project's tempo: applies each change of the choice. */
function useFollow(w: Workspace, s: MatchState) {
  const on = w.query.matchBpm != null;
  const fields = JSON.stringify(matchQuery(s));
  const setQuery = w.setQuery;
  useEffect(() => {
    // Without a tempo (the field was emptied) the last match stays.
    if (!on || fields === "{}") return;
    const apply = () => setQuery((q) => {
      const next = { ...q, ...NO_MATCH, ...(JSON.parse(fields) as Partial<Query>) };
      return JSON.stringify(next) === JSON.stringify(q) ? q : { ...next, offset: 0 };
    });
    if (!s.live) return apply();
    const timer = window.setTimeout(apply, REST_MS);
    return () => window.clearTimeout(timer);
  }, [on, fields, s.live, setQuery]);
}

/** Packs and genres with the most sounds that fit, counted with the other filters on. */
function useFitting(w: Workspace, s: MatchState) {
  const [found, setFound] = useState<{ packs: { id: string; count: number }[]; genres: { value: string; count: number }[] }>({ packs: [], genres: [] });
  const query = usable(s.project?.bpm)
    ? JSON.stringify({ ...w.query, ...matchQuery(s), text: "", hideDemo: w.preferences?.showDemoSounds === false })
    : "";
  useEffect(() => {
    if (!query) return setFound({ packs: [], genres: [] });
    let active = true;
    const timer = window.setTimeout(() => {
      const search = JSON.parse(query);
      void Promise.all([
        call<{ id: string; count: number }[]>("matching_packs", { query: search }),
        call<{ smart?: { genres: { value: string; count: number }[] } }>("library_facets", { query: { ...search, pack: undefined } }),
      ])
        .then(([packs, facets]) => active && setFound({ packs: packs ?? [], genres: facets?.smart?.genres ?? [] }))
        .catch(() => {});
    }, 150);
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [query]);
  return found;
}

function Panel({ w, s, close }: { w: Workspace; s: MatchState; close: () => void }) {
  const [recent, setRecent] = useState<Project[]>([]);
  const [text, setText] = useState("");
  const typing = useRef(false);
  const { packs, genres } = useFitting(w, s);
  const on = w.query.matchBpm != null;
  const project = s.project;
  const ready = usable(project?.bpm);
  useEffect(() => {
    void askFl(false, true);
    void call<Project[]>("project_match_recent").then((list) => setRecent(Array.isArray(list) ? list : [])).catch(() => {});
  }, []);
  useEffect(() => {
    if (!typing.current) setText(project?.bpm ? String(Math.round(project.bpm * 10) / 10) : "");
  }, [project?.bpm]);
  const patch = (next: Partial<Query>) => w.setQuery((q) => ({ ...q, ...next, offset: 0 }));
  const pick = () => void call<Project | null>("project_match_pick").then((found) => found && chooseProject(found)).catch(w.fail);
  const genre = w.query.genre ?? "";
  return (
    <div className="project-match">
      <div className="project-now">
        <div>
          <strong>{project?.name || t(s.source === "fl" ? "New project in FL Studio" : project ? "Your tempo" : "No project yet")}</strong>
          <small role="status">
            {s.status === "checking" ? <><LoaderCircle size={12} className="spin" /> {t("Asking FL Studio…")}</> : sourceText(s)}
          </small>
        </div>
        <IconButton label="Read from FL Studio" onClick={() => void askFl(true)}><RefreshCw size={15} /></IconButton>
      </div>
      {s.restart && <p className="project-note">{t("Restart FL Studio once to read its tempo live.")}</p>}
      <div className="project-tempo">
        <label>
          <span>BPM</span>
          <input
            type="number"
            min={20}
            max={400}
            step="any"
            inputMode="decimal"
            value={text}
            placeholder="—"
            onFocus={() => { typing.current = true; }}
            onBlur={() => { typing.current = false; }}
            onChange={(e) => {
              setText(e.target.value);
              const n = e.target.valueAsNumber;
              typeTempo(Number.isFinite(n) ? n : null);
            }}
          />
        </label>
        <div>
          <span>{t("Key")}</span>
          <strong>{project?.key ?? "—"}</strong>
        </div>
      </div>
      <div className="project-files">
        <button type="button" onClick={pick}><FolderOpen size={14} aria-hidden="true" /> {t("Choose a .flp file")}</button>
        {recent.filter((r) => r.name !== project?.name).slice(0, 2).map((r) => (
          <button type="button" key={r.name} title={r.name} onClick={() => chooseProject(r)}>
            <span>{r.name}</span> <small>{r.bpm ? tempoLabel(r.bpm) : ""}</small>
          </button>
        ))}
      </div>
      <div className="project-range" role="group" aria-label={t("How close")}>
        <span>{t("How close")}</span>
        {RANGES.map((range) => (
          <button type="button" key={range} aria-pressed={s.range === range} onClick={() => setOptions({ range })}>±{range}</button>
        ))}
      </div>
      <Toggle label="Count half and double time" checked={s.halfDouble} onChange={(halfDouble) => setOptions({ halfDouble })} />
      <Toggle label="Only keys that mix" checked={s.useKey && !!project?.key} disabled={!project?.key} onChange={(useKey) => setOptions({ useKey })} />
      <label className="form-field">
        {t("What are you making?")}
        <select value={genre} onChange={(e) => patch({ genre: e.target.value || undefined })}>
          <option value="">{t("Any genre")}</option>
          {genre && !genres.some((g) => g.value === genre) && <option value={genre}>{t(genre)}</option>}
          {genres.map((g) => <option key={g.value} value={g.value}>{t(g.value)} ({g.count.toLocaleString()})</option>)}
        </select>
      </label>
      {ready && packs.length > 0 && (
        <div className="project-packs">
          <span>{t("Packs that fit")}</span>
          {packs.slice(0, 4).map(({ id, count }) => {
            const pack = w.packs.find((p) => p.id === id);
            return pack && (
              <button
                type="button"
                key={id}
                aria-pressed={w.pack === id}
                onClick={() => {
                  w.setPack(w.pack === id ? undefined : id);
                  patch({ ...matchQuery(s), sort: "match" });
                  close();
                }}
              >
                <PackArt name={pack.name} color={pack.color} coverAssetId={pack.coverAssetId} small />
                <span>{pack.name}</span>
                <small>{count.toLocaleString()}</small>
              </button>
            );
          })}
        </div>
      )}
      <div className="project-action">{on ? (
        <GlassButton lens={false} className="button secondary" onClick={() => { patch({ ...NO_MATCH, sort: undefined }); close(); }}>{t("Stop matching")}</GlassButton>
      ) : (
        <GlassButton lens={false} className="button primary" disabled={!ready} onClick={() => { patch({ ...matchQuery(s), sort: "match" }); close(); }}>{t("Show sounds that fit")}</GlassButton>
      )}</div>
    </div>
  );
}

/** Matches the library to the tempo and key of the user's project. */
export function ProjectMatch({ w }: { w: Workspace }) {
  const s = useProjectMatch();
  const [open, setOpen] = useState(false);
  useFollow(w, s);
  const on = w.query.matchBpm != null;
  // FL's tempo as it moves, a moment ahead of the list.
  const now = s.live && usable(s.project?.bpm) ? s.project.bpm : undefined;
  const bpm = on ? (now ?? w.query.matchBpm) : now;
  return (
    <GlassPopover
      label="Match my project"
      open={open}
      onOpenChange={setOpen}
      align="start"
      className="project-match-popover"
      trigger={
        <button className={`catalog-filter ${on ? "active" : ""}`} aria-label={t("Match my project")}>
          <Link2 size={15} className="catalog-filter-lead" aria-hidden="true" />
          {now != null && <span className="fl-live" title={t("Live from FL Studio")}>FL</span>}
          {bpm != null ? tempoLabel(bpm) : t("Match my project")}
          <ChevronDown size={14} className="catalog-filter-caret" />
        </button>
      }
    >
      <Panel w={w} s={s} close={() => setOpen(false)} />
    </GlassPopover>
  );
}
