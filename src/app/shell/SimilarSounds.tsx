import { useEffect, useState } from "react";
import { LoaderCircle, Pause, Play, Sparkles } from "lucide-react";
import { call, remote } from "../../lib/api";
import { t } from "../../lib/i18n";
import { usePlayback } from "../../hooks/playback";
import type { Workspace } from "../../hooks/useWorkspace";
import type { Sample } from "../../lib/types";
import { PackArt } from "../../components/ui/Waveform";

type SimilarResponse = {
  status: "ready" | "pending";
  results: { id: string; match: number }[];
};

type Filters = { compatibleKey: boolean; matchTempo: boolean };

/** "More like this": sounds whose fingerprint is closest, with match %. */
export function SimilarSounds({ sample, w }: { sample: Sample; w: Workspace }) {
  const [filters, setFilters] = useState<Filters>({ compatibleKey: false, matchTempo: false });
  const [state, setState] = useState<{ status: "loading" | "ready" | "pending" | "error"; items: { sample: Sample; match: number }[] }>({ status: "loading", items: [] });
  const playback = usePlayback();

  useEffect(() => {
    let active = true;
    setState({ status: "loading", items: [] });
    const params = new URLSearchParams({ limit: "24" });
    if (filters.compatibleKey) params.set("compatibleKey", "true");
    if (filters.matchTempo) params.set("bpmTolerance", "3");
    remote<SimilarResponse>("GET", `/v1/sounds/${sample.id}/similar?${params}`)
      .then(async (data) => {
        if (!active) return;
        if (data.status !== "ready") return setState({ status: "pending", items: [] });
        const samples = await call<Sample[]>("samples_by_ids", { ids: data.results.map((r) => r.id) });
        const byId = new Map(samples.map((s) => [s.id, s]));
        if (active)
          setState({
            status: "ready",
            items: data.results.flatMap((r) => (byId.get(r.id) ? [{ sample: byId.get(r.id)!, match: r.match }] : [])),
          });
      })
      .catch(() => active && setState({ status: "error", items: [] }));
    return () => { active = false; };
  }, [sample.id, filters]);

  return (
    <section className="similar" aria-label={t("More like this")}>
      <header>
        <Sparkles size={16} />
        <h3>{t("More like this")}</h3>
      </header>
      <div className="similar-filters" role="group" aria-label={t("Similarity filters")}>
        <button type="button" aria-pressed={filters.compatibleKey} onClick={() => setFilters((f) => ({ ...f, compatibleKey: !f.compatibleKey }))}>
          {t("Compatible key")}
        </button>
        <button type="button" aria-pressed={filters.matchTempo} onClick={() => setFilters((f) => ({ ...f, matchTempo: !f.matchTempo }))}>
          {t("Same tempo")}
        </button>
      </div>
      {state.status === "loading" && <p className="similar-note"><LoaderCircle size={14} className="spin" /> {t("Finding similar sounds…")}</p>}
      {state.status === "pending" && <p className="similar-note">{t("This sound is still being analysed. Try again in a moment.")}</p>}
      {state.status === "error" && <p className="similar-note">{t("Similar sounds are not available right now.")}</p>}
      {state.status === "ready" && !state.items.length && <p className="similar-note">{t("No close matches with these filters.")}</p>}
      <ul className="similar-list">
        {state.items.map(({ sample: s, match }) => {
          const playing = playback.sampleId === s.id && playback.playing;
          return (
            <li key={s.id}>
              <button type="button" className="similar-play" aria-label={`${t(playing ? "Pause" : "Preview")}: ${s.name}`} onClick={() => void w.toggle(s)}>
                {playing ? <Pause size={14} fill="currentColor" /> : <Play size={14} fill="currentColor" />}
              </button>
              <PackArt small color={s.color} coverAssetId={s.coverAssetId} />
              <button type="button" className="similar-name" onClick={() => w.choose(s)} title={s.name}>
                <strong>{s.name}</strong>
                <small>{s.pack}</small>
              </button>
              <span className="similar-match" style={{ "--match": `${match}%` } as React.CSSProperties}>{match}%</span>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
