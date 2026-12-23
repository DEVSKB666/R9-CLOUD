import { useCallback, useEffect, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { AudioWaveform, FileAudio, LoaderCircle, Play, RefreshCw, Sparkles, Wand2 } from "lucide-react";
import { call, errorMessage } from "../../lib/api";
import { t } from "../../lib/i18n";
import { askAi } from "../../lib/search/aiSearch";
import { parseSmartQuery } from "../../lib/search/smartQuery";
import type { Query, Sample, SearchResult } from "../../lib/types";
import type { Workspace } from "../../hooks/useWorkspace";
import { PackPrepare } from "../library/PackPrepare";
import { AiBadge } from "../../app/shell/AiSearch";
import { attempts, briefFromAi, briefFromTrack, describeBrief, matchQuery, SLOTS, type Brief, type KitSlot } from "./kit";
import "./studio.css";

const AUDIO = /\.(wav|mp3|flac|aiff?|m4a|ogg)$/i;
const PER_SLOT = 12;

interface Track {
  path: string;
  name: string | null;
  bpm: number | null;
  key: string | null;
  duration: number;
}

interface SlotResult {
  slot: KitSlot;
  options: Sample[];
  pick: number;
}

async function search(w: Workspace, query: Partial<Query>, limit: number) {
  return call<SearchResult>("library_search", {
    query: { text: "", offset: 0, limit, hideDemo: w.preferences?.showDemoSounds === false, ...query },
  });
}

/** Real sounds from the library for every slot, with the fallbacks of `attempts`. */
async function buildKit(w: Workspace, brief: Brief): Promise<SlotResult[]> {
  return Promise.all(
    SLOTS.map(async (slot) => {
      for (const query of attempts(slot, brief)) {
        const r = await search(w, query, PER_SLOT).catch(() => null);
        if (r?.samples.length) return { slot, options: r.samples, pick: 0 };
      }
      return { slot, options: [], pick: 0 };
    }),
  );
}

export default function StudioPage({ w }: { w: Workspace }) {
  const [tab, setTab] = useState<"kit" | "match">("kit");
  const [sentence, setSentence] = useState("");
  const [brief, setBrief] = useState<Brief | null>(null);
  const [fromAi, setFromAi] = useState(false);
  const [kit, setKit] = useState<SlotResult[]>([]);
  const [building, setBuilding] = useState(false);
  const [track, setTrack] = useState<Track | null>(null);
  const [analysing, setAnalysing] = useState(false);
  const [matches, setMatches] = useState<Sample[] | null>(null);
  const [dropping, setDropping] = useState(false);

  const build = useCallback(
    async (next: Brief, ai: boolean) => {
      setBrief(next);
      setFromAi(ai);
      setBuilding(true);
      try {
        setKit(await buildKit(w, next));
      } catch (e) {
        w.notify(errorMessage(e), true);
      } finally {
        setBuilding(false);
      }
    },
    [w],
  );

  async function fromSentence() {
    const text = sentence.trim();
    if (!text || building) return;
    setBuilding(true);
    try {
      await build(briefFromAi(await askAi(text)), true);
    } catch {
      // AI is off or unreachable: read tempo, key and genre from the words.
      const smart = parseSmartQuery(text).filters;
      const bpm = smart.bpmMin != null && smart.bpmMax != null ? Math.round((smart.bpmMin + smart.bpmMax) / 2) : undefined;
      await build({ genre: smart.textGenre, bpm, keyRoot: smart.keyRoot, keyMode: smart.keyMode }, false);
    }
  }

  const analyse = useCallback(
    async (path: string) => {
      setAnalysing(true);
      setMatches(null);
      try {
        const found = await call<Omit<Track, "path">>("analyze_track", { path });
        setTrack({ ...found, path });
      } catch (e) {
        w.notify(errorMessage(e), true);
      } finally {
        setAnalysing(false);
      }
    },
    [w],
  );

  async function choose() {
    const picked = await call<string | null>("stems_pick_file").catch(() => null);
    if (picked) await analyse(picked);
  }

  // Native file drop gives a real path on this computer; the file is not uploaded.
  useEffect(() => {
    if (!isTauri() || tab !== "match") return;
    let unlisten: (() => void) | undefined;
    let alive = true;
    void import("@tauri-apps/api/webview").then(({ getCurrentWebview }) =>
      getCurrentWebview()
        .onDragDropEvent((event) => {
          const payload = event.payload;
          if (payload.type === "enter" || payload.type === "over") setDropping(true);
          else if (payload.type === "leave") setDropping(false);
          else if (payload.type === "drop") {
            setDropping(false);
            const file = payload.paths.find((p) => AUDIO.test(p));
            if (file) void analyse(file);
            else if (payload.paths.length) w.notify(t("Choose an audio file (WAV, MP3, FLAC, AIFF, M4A, OGG)"), true);
          }
        })
        .then((stop) => {
          if (alive) unlisten = stop;
          else stop();
        }),
    );
    return () => {
      alive = false;
      unlisten?.();
    };
  }, [tab, analyse, w]);

  async function findMatches() {
    if (!track) return;
    try {
      const r = await search(w, { ...matchQuery(briefFromTrack(track)), sort: "bpm" }, 40);
      setMatches(r.samples);
    } catch (e) {
      w.notify(errorMessage(e), true);
    }
  }

  const ids = kit.map((s) => s.options[s.pick]?.id).filter((id): id is string => !!id);

  return (
    <div className="studio-page">
      <header className="studio-head">
        <div>
          <h1>{t("AI Studio")}</h1>
          <p>{t("Build a kit from one sentence, or find sounds that fit your own track.")}</p>
        </div>
        <div className="studio-tabs" role="tablist" aria-label={t("AI Studio")}>
          <button role="tab" aria-selected={tab === "kit"} className={tab === "kit" ? "active" : ""} onClick={() => setTab("kit")}>
            <Wand2 size={15} />
            {t("Kit Builder")}
          </button>
          <button role="tab" aria-selected={tab === "match"} className={tab === "match" ? "active" : ""} onClick={() => setTab("match")}>
            <AudioWaveform size={15} />
            {t("Match my track")}
          </button>
        </div>
      </header>

      {tab === "kit" ? (
        <section className="studio-panel" aria-label={t("Kit Builder")}>
          <form
            className="studio-prompt"
            onSubmit={(e) => {
              e.preventDefault();
              void fromSentence();
            }}
          >
            <Sparkles size={16} aria-hidden />
            <input
              value={sentence}
              onChange={(e) => setSentence(e.target.value)}
              placeholder={t("A kit for afro house, 122 BPM, A minor")}
              aria-label={t("Describe the kit")}
              maxLength={200}
            />
            <button className="button" type="submit" disabled={!sentence.trim() || building}>
              {building ? <LoaderCircle size={15} className="spin" /> : <Wand2 size={15} />}
              {t("Build kit")}
            </button>
          </form>
          {brief && <KitResult w={w} brief={brief} fromAi={fromAi} kit={kit} setKit={setKit} building={building} ids={ids} />}
          {!brief && !building && <p className="studio-empty">{t("Describe the track you are making. The kit uses real sounds from your library that match its tempo, key and genre.")}</p>}
        </section>
      ) : (
        <section className="studio-panel" aria-label={t("Match my track")}>
          <div className={`studio-drop${dropping ? " dropping" : ""}`}>
            <FileAudio size={28} aria-hidden />
            <strong>{t("Drop a song or loop here")}</strong>
            <span>{t("Tempo and key are read on this computer. The file is not uploaded.")}</span>
            <button className="button secondary" onClick={() => void choose()} disabled={analysing}>
              {t("Choose a file")}
            </button>
          </div>
          {analysing && (
            <p className="studio-empty">
              <LoaderCircle size={15} className="spin" /> {t("Reading tempo and key…")}
            </p>
          )}
          {track && !analysing && (
            <div className="studio-track">
              <div>
                <strong>{track.name ?? track.path.split(/[\\/]/).pop()}</strong>
                <dl>
                  <div>
                    <dt>BPM</dt>
                    <dd>{track.bpm ? Math.round(track.bpm) : t("Not found")}</dd>
                  </div>
                  <div>
                    <dt>{t("Key")}</dt>
                    <dd>{track.key ?? t("Not found")}</dd>
                  </div>
                </dl>
              </div>
              <div className="studio-actions">
                <button className="button" onClick={() => void findMatches()} disabled={!track.bpm && !track.key}>
                  {t("Find sounds that fit")}
                </button>
                <button
                  className="button secondary"
                  onClick={() => {
                    setTab("kit");
                    void build(briefFromTrack(track), false);
                  }}
                  disabled={!track.bpm && !track.key}
                >
                  {t("Build a kit for this track")}
                </button>
              </div>
            </div>
          )}
          {matches && (
            <div className="studio-list">
              {matches.length === 0 ? (
                <p className="studio-empty">{t("No sounds in your library match this tempo and key yet.")}</p>
              ) : (
                matches.map((sample) => <SoundRow key={sample.id} w={w} sample={sample} />)
              )}
            </div>
          )}
        </section>
      )}
    </div>
  );
}

function KitResult({
  w,
  brief,
  fromAi,
  kit,
  setKit,
  building,
  ids,
}: {
  w: Workspace;
  brief: Brief;
  fromAi: boolean;
  kit: SlotResult[];
  setKit: (next: SlotResult[]) => void;
  building: boolean;
  ids: string[];
}) {
  const summary = describeBrief(brief);
  return (
    <div className="studio-kit">
      <div className="studio-kit-head">
        <span>
          {summary || t("Any tempo and key")}
          {fromAi && <AiBadge />}
        </span>
        {ids.length > 0 && !building && <PackPrepare ids={ids} />}
      </div>
      {building && kit.length === 0 ? (
        <p className="studio-empty">
          <LoaderCircle size={15} className="spin" /> {t("Choosing sounds…")}
        </p>
      ) : (
        <div className="studio-list">
          {kit.map((row, index) => {
            const sample = row.options[row.pick];
            return (
              <div className="studio-slot" key={row.slot.id}>
                <span className="studio-slot-name">{t(row.slot.label)}</span>
                {sample ? (
                  <SoundRow w={w} sample={sample}>
                    <button
                      className="icon-button"
                      title={t("Try another")}
                      aria-label={`${t("Try another")} ${t(row.slot.label)}`}
                      disabled={row.options.length < 2}
                      onClick={() => {
                        const next = kit.slice();
                        next[index] = { ...row, pick: (row.pick + 1) % row.options.length };
                        setKit(next);
                      }}
                    >
                      <RefreshCw size={14} />
                    </button>
                  </SoundRow>
                ) : (
                  <span className="studio-missing">{t("No sound of this kind in your library yet")}</span>
                )}
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}

function SoundRow({ w, sample, children }: { w: Workspace; sample: Sample; children?: React.ReactNode }) {
  return (
    <div className="studio-sound">
      <button className="icon-button" onClick={() => void w.toggle(sample)} aria-label={`${t("Play")} ${sample.name}`}>
        <Play size={14} />
      </button>
      <button className="studio-sound-name" onClick={() => w.choose(sample)}>
        <strong>{sample.name}</strong>
        <span>{sample.pack}</span>
      </button>
      <span className="studio-sound-meta">{[sample.bpm ? `${Math.round(sample.bpm)} BPM` : "", sample.key ?? ""].filter(Boolean).join("  ")}</span>
      {children}
    </div>
  );
}
