import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import {
  Download,
  FolderOpen,
  GripVertical,
  LoaderCircle,
  Pause,
  Play,
  FileAudio,
  Repeat,
  Square,
} from "lucide-react";
import { call, errorMessage } from "../../lib/api";
import { t } from "../../lib/i18n";
import { GlassSwitch } from "../../components/glassyui/glass-switch";
import { SplitPrism, StemGlyph } from "../../components/art";
import {
  STEMS,
  jobFraction,
  useStems,
  type JobProgress,
  type Lane,
  type Leftover,
  type StemFile,
  type StemName,
} from "./useStems";
import { STEM_COLORS as COLORS, STEM_LABELS as LABELS, StemsHistory } from "./StemsHistory";
import { STAGE_LABELS as STAGES } from "./StemsJobIndicator";
import "./stems.css";

/** Ordered steps shown under the progress, so users know where the job is. */
const STEPS = ["decoding", "loading", "separating", "writing"] as const;
const AUDIO = /\.(wav|mp3|flac|aiff?|m4a|ogg|aac|wv)$/i;

function clock(seconds: number) {
  if (!Number.isFinite(seconds) || seconds < 0) seconds = 0;
  const m = Math.floor(seconds / 60);
  const s = Math.floor(seconds % 60);
  return `${m}:${s.toString().padStart(2, "0")}`;
}
const fileName = (path: string) => path.split(/[\\/]/).pop() ?? path;

/** Mirrored peak lane, brighter where the playhead has passed. */
function LaneWave({ peaks, color, progress }: { peaks: number[]; color: string; progress: number }) {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const canvas = ref.current;
    if (!canvas) return;
    const draw = () => {
      const ratio = window.devicePixelRatio || 1;
      const { width, height } = canvas.getBoundingClientRect();
      if (!width || !height) return;
      canvas.width = Math.round(width * ratio);
      canvas.height = Math.round(height * ratio);
      const ctx = canvas.getContext("2d");
      if (!ctx) return;
      ctx.scale(ratio, ratio);
      ctx.clearRect(0, 0, width, height);
      const bars = Math.max(1, Math.floor(width / 3));
      const mid = height / 2;
      for (let i = 0; i < bars; i++) {
        const from = Math.floor((i / bars) * peaks.length);
        const to = Math.max(from + 1, Math.floor(((i + 1) / bars) * peaks.length));
        let v = 0;
        for (let j = from; j < to && j < peaks.length; j++) v = Math.max(v, peaks[j]);
        const h = Math.max(1, v * (height - 6));
        ctx.globalAlpha = i / bars <= progress ? 1 : 0.38;
        ctx.fillStyle = color;
        ctx.fillRect(i * 3, mid - h / 2, 2, h);
      }
    };
    draw();
    const observer = new ResizeObserver(draw);
    observer.observe(canvas);
    return () => observer.disconnect();
  }, [peaks, color, progress]);
  return <canvas ref={ref} className="stem-wave" aria-hidden="true" />;
}

function useStemDrag(notify: (message: string, error?: boolean) => void) {
  const gesture = useRef<string | null>(null);
  useEffect(() => {
    const release = () => {
      const id = gesture.current;
      if (id) {
        gesture.current = null;
        void call("cancel_sample_drag", { gestureId: id }).catch(() => {});
      }
    };
    window.addEventListener("pointerup", release);
    window.addEventListener("blur", release);
    return () => {
      window.removeEventListener("pointerup", release);
      window.removeEventListener("blur", release);
    };
  }, []);
  return useCallback(
    async (path: string) => {
      const id = crypto.randomUUID();
      gesture.current = id;
      try {
        await call("start_stem_drag", { path, gestureId: id });
      } catch (e) {
        notify(errorMessage(e), true);
      } finally {
        if (gesture.current === id) gesture.current = null;
      }
    },
    [notify],
  );
}

function InstallPanel({
  stems,
}: {
  stems: ReturnType<typeof useStems>;
}) {
  const { status, installing, transfers, install } = stems;
  if (!status) return null;
  if (!status.supported)
    return (
      <section className="stems-install">
        <h2>{t("Stem separation isn't available on this computer yet")}</h2>
        <p>{t("It works on Mac (Apple silicon and Intel) and 64-bit Windows.")}</p>
      </section>
    );
  const parts = ["stems-model", "stems-runtime"].map((id) => transfers[id]).filter(Boolean);
  const received = parts.reduce((sum, p) => sum + (p?.received ?? 0), 0);
  const total = parts.reduce((sum, p) => sum + (p?.total ?? 0), 0);
  const verifying = parts.some((p) => p?.state === "verifying" || p?.state === "preparing");
  const percent = total ? Math.round((received / total) * 100) : 0;
  return (
    <section className="stems-install" aria-live="polite">
      <h2>{t("Add stem separation")}</h2>
      <p>
        {t("A one-time download adds the separation engine to this computer. Songs are processed here and never uploaded.")}
      </p>
      {installing ? (
        <div className="stems-meter" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent}>
          <span style={{ transform: `scaleX(${verifying ? 1 : percent / 100})` }} />
          <small>
            {verifying ? t("Checking files…") : total ? `${t("Downloading")} ${percent}%` : t("Connecting…")}
          </small>
        </div>
      ) : (
        <button className="button primary" onClick={() => void install()}>
          <Download size={16} />
          {t("Download engine")}
        </button>
      )}
    </section>
  );
}

function Options({
  stems,
  path,
  setPath,
  chosen,
  setChosen,
  leftover,
  setLeftover,
  hq,
  setHq,
}: {
  stems: ReturnType<typeof useStems>;
  path: string;
  setPath: (path: string) => void;
  chosen: StemName[];
  setChosen: (value: StemName[]) => void;
  leftover: Leftover;
  setLeftover: (value: Leftover) => void;
  hq: boolean;
  setHq: (value: boolean) => void;
}) {
  const choose = async () => {
    const picked = await call<string | null>("stems_pick_file").catch(() => null);
    if (picked) setPath(picked);
  };
  const toggle = (stem: StemName) =>
    setChosen(chosen.includes(stem) ? chosen.filter((s) => s !== stem) : STEMS.filter((s) => s === stem || chosen.includes(s)));
  const ready = !!path && chosen.length > 0 && !stems.running;
  return (
    <div className="stems-options">
      <div className="stems-field">
        <span className="stems-label">{t("Song")}</span>
        <button className="stems-song" onClick={() => void choose()} disabled={stems.running}>
          <FileAudio size={16} />
          <span>{path ? fileName(path) : t("Choose a song")}</span>
        </button>
      </div>

      <fieldset className="stems-field">
        <legend className="stems-label">{t("Stems to keep")}</legend>
        <div className="stems-chips">
          {STEMS.map((stem) => (
            <button
              key={stem}
              className="stems-chip"
              aria-pressed={chosen.includes(stem)}
              style={{ "--stem": COLORS[stem] } as React.CSSProperties}
              onClick={() => toggle(stem)}
              disabled={stems.running}
            >
              <StemGlyph stem={stem} size={17} />
              {t(LABELS[stem])}
            </button>
          ))}
        </div>
      </fieldset>

      <fieldset className="stems-field">
        <legend className="stems-label">{t("Everything else")}</legend>
        <div className="stems-segment" role="radiogroup">
          {(
            [
              ["track", "Own track"],
              ["instruments", "Into instruments"],
              ["drop", "Leave out"],
            ] as const
          ).map(([value, label]) => (
            <button
              key={value}
              role="radio"
              aria-checked={leftover === value}
              onClick={() => setLeftover(value)}
              disabled={stems.running}
            >
              {t(label)}
            </button>
          ))}
        </div>
      </fieldset>

      <label className="stems-hq">
        <span>
          <strong>{t("Cleaner drums")}</strong>
          <small>{t("Runs a second pass on what's left. Takes about twice as long.")}</small>
        </span>
        <GlassSwitch
          checked={hq}
          onCheckedChange={setHq}
          disabled={stems.running || !chosen.includes("drums")}
          aria-label={t("Cleaner drums")}
        />
      </label>

      {stems.running ? (
        <button className="button secondary stems-go" onClick={stems.cancel}>
          <Square size={14} />
          {t("Cancel")}
        </button>
      ) : (
        <button
          className="button primary stems-go"
          disabled={!ready}
          onClick={() => void stems.start(path, chosen, leftover, hq && chosen.includes("drums"))}
        >
          {t("Split song")}
        </button>
      )}
    </div>
  );
}

function GhostLanes({
  names,
  job,
  dropping,
  installed,
  onPick,
}: {
  names: string[];
  job: JobProgress | null;
  dropping: boolean;
  installed: boolean;
  onPick: () => void;
}) {
  const running = !!job && !["done", "error", "cancelled"].includes(job.stage);
  const fraction = jobFraction(job);
  return (
    <div
      className={`stems-console is-ghost ${dropping ? "is-dropping" : ""} ${running ? "is-running" : ""}`}
      style={{ "--sweep": fraction } as React.CSSProperties}
    >
      {names.map((name) => (
        <div key={name} className="stem-lane" style={{ "--stem": COLORS[name] } as React.CSSProperties}>
          <div className="stem-head">
            <span className="stem-glyph">
              <StemGlyph stem={name} size={16} />
            </span>
            <span>{t(LABELS[name])}</span>
          </div>
          <div className="stem-track">
            <div className="stem-sweep" />
          </div>
        </div>
      ))}
      <div className="stems-overlay" aria-live="polite">
        {running ? (
          <div className="stems-progress-card">
            <span className="stems-percent">{Math.round(fraction * 100)}%</span>
            <strong>{t(STAGES[job!.stage] ?? "Separating")}</strong>
            {job?.total && (job.stage === "separating" || job.stage === "refining") ? (
              <small>
                {t("Section")} {job.done ?? 0} / {job.total}
              </small>
            ) : null}
            <ol className="stems-steps" aria-label={t("Steps")}>
              {STEPS.map((step, i) => {
                const at = STEPS.indexOf(
                  (job!.stage === "refining" ? "separating" : job!.stage) as (typeof STEPS)[number],
                );
                return (
                  <li key={step} className={i < at ? "is-done" : i === at ? "is-now" : ""}>
                    {t(STAGES[step])}
                  </li>
                );
              })}
            </ol>
            <span className="stems-leave">{t("You can keep browsing; progress stays in the top bar.")}</span>
          </div>
        ) : !installed ? (
          <div className="stems-drop is-locked">
            <strong>{t("Add stem separation to start")}</strong>
            <span>{t("Download the engine from the panel on the left.")}</span>
          </div>
        ) : (
          <button className="stems-drop" onClick={onPick}>
            <SplitPrism size={220} />
            <strong>{dropping ? t("Release to load the song") : t("Drop a song here")}</strong>
            <span>{t("WAV, MP3, FLAC, AIFF, M4A or OGG")}</span>
          </button>
        )}
      </div>
    </div>
  );
}

function Mixer({
  stems,
  notify,
}: {
  stems: ReturnType<typeof useStems>;
  notify: (message: string, error?: boolean) => void;
}) {
  const set = stems.set!;
  const player = stems.player;
  const duration = player?.duration || set.stems[0]?.duration || 0;
  const progress = duration ? (player?.position ?? 0) / duration : 0;
  const drag = useStemDrag(notify);
  const anySolo = stems.lanes.some((lane) => lane.solo);
  const seek =(event: React.PointerEvent<HTMLDivElement>) => {
    const box = event.currentTarget.getBoundingClientRect();
    const at = Math.min(1, Math.max(0, (event.clientX - box.left) / box.width));
    void stems.control("seek", at * duration);
  };
  const exportAll = async () => {
    try {
      const out = await call<string | null>("stems_export", { folder: set.folder });
      if (out) notify(t("Stems exported."));
    } catch (e) {
      notify(errorMessage(e), true);
    }
  };
  return (
    <div className="stems-console">
      <header className="stems-transport">
        <button
          className="stems-play"
          onClick={() => void stems.control("toggle")}
          aria-label={player?.playing ? t("Pause") : t("Play")}
        >
          {player?.playing ? <Pause size={18} /> : <Play size={18} />}
        </button>
        <div className="stems-title">
          <strong title={set.title}>{set.title}</strong>
          <span>
            {clock(player?.position ?? 0)} / {clock(duration)}
          </span>
        </div>
        <button
          className="stems-icon"
          aria-pressed={player?.looping ?? false}
          aria-label={t("Loop")}
          title={t("Loop")}
          onClick={() => void stems.control("loop", player?.looping ? 0 : 1)}
        >
          <Repeat size={16} />
        </button>
        <button className="button secondary" onClick={() => void call("stems_reveal", { path: set.folder }).catch((e) => notify(errorMessage(e), true))}>
          <FolderOpen size={15} />
          {t("Show in folder")}
        </button>
        <button className="button primary" onClick={() => void exportAll()}>
          <Download size={15} />
          {t("Export stems")}
        </button>
      </header>
      <div className="stems-lanes">
        {set.stems.map((file: StemFile, index) => {
          const lane: Lane = stems.lanes[index] ?? { gain: 1, mute: false, solo: false };
          const label = t(LABELS[file.name] ?? file.name);
          return (
            <div
              key={file.path}
              className={`stem-lane ${(anySolo ? !lane.solo : lane.mute) ? "is-muted" : ""}`}
              style={{ "--stem": COLORS[file.name] ?? COLORS.residual } as React.CSSProperties}
            >
              <div className="stem-head is-mixer">
                <button
                  className="stem-grip"
                  onPointerDown={() => void drag(file.path)}
                  aria-label={`${t("Drag into your DAW")}: ${label}`}
                  title={t("Drag into your DAW")}
                >
                  <GripVertical size={15} />
                </button>
                <div className="stem-name">
                  <span className="stem-glyph">
                    <StemGlyph stem={file.name} size={16} />
                  </span>
                  <span title={label}>{label}</span>
                </div>
                <div className="stem-toggles">
                  <button
                    aria-pressed={lane.mute}
                    aria-label={`${t("Mute")} ${label}`}
                    onClick={() => stems.setLane(index, { mute: !lane.mute })}
                  >
                    M
                  </button>
                  <button
                    aria-pressed={lane.solo}
                    aria-label={`${t("Solo")} ${label}`}
                    onClick={() => stems.setLane(index, { solo: !lane.solo })}
                  >
                    S
                  </button>
                </div>
                <input
                  type="range"
                  min={0}
                  max={1.5}
                  step={0.01}
                  value={lane.gain}
                  aria-label={`${t("Level")} ${label}`}
                  onChange={(e) => stems.setLane(index, { gain: Number(e.target.value) })}
                />
              </div>
              <div className="stem-track" onPointerDown={seek}>
                <LaneWave peaks={file.peaks} color={COLORS[file.name] ?? COLORS.residual} progress={progress} />
              </div>
            </div>
          );
        })}
        <div className="stems-playhead" style={{ "--at": progress } as React.CSSProperties} aria-hidden="true" />
      </div>
    </div>
  );
}

export function StemsPage({ notify }: { notify: (message: string, error?: boolean) => void }) {
  const stems = useStems(notify);
  const [path, setPath] = useState("");
  const [chosen, setChosen] = useState<StemName[]>([...STEMS]);
  const [leftover, setLeftover] = useState<Leftover>("track");
  const [hq, setHq] = useState(false);
  const [dropping, setDropping] = useState(false);
  const [tab, setTab] = useState<"split" | "history">("split");
  const installed = !!stems.status?.installed;

  // Native file drop (gives real paths, unlike HTML5 drop).
  useEffect(() => {
    if (!isTauri()) return;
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
            if (file) {
              setPath(file);
              stems.clear();
            } else if (payload.paths.length) notify(t("Choose an audio file (WAV, MP3, FLAC, AIFF, M4A, OGG)"), true);
          }
        })
        .then((f) => {
          if (alive) unlisten = f;
          else f();
        }),
    );
    return () => {
      alive = false;
      unlisten?.();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [notify]);

  // Space toggles playback when the page owns the keyboard.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      if (event.code !== "Space" || !stems.set) return;
      if (target && (target.closest("input, textarea, button, [contenteditable]") ?? null)) return;
      event.preventDefault();
      void stems.control("toggle");
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [stems]);

  const pick = async () => {
    const picked = await call<string | null>("stems_pick_file").catch(() => null);
    if (picked) {
      setPath(picked);
      stems.clear();
    }
  };

  const ghost = useMemo(() => {
    const names: string[] = [...chosen];
    if (leftover === "track") names.push("residual");
    return names.length ? names : [...STEMS];
  }, [chosen, leftover]);

  const openFromHistory = async (folder: string) => {
    await stems.open(folder);
    setTab("split");
  };
  const removeFromHistory = async (folder: string) => {
    await stems.remove(folder);
    notify(t("Stems deleted."));
  };

  return (
    <div className="stems-page">
      <header className="stems-heading">
        <div className="stems-heading-text">
          <h1>{t("Stems")}</h1>
          <p>{t("Pull drums, bass, instruments and vocals out of any song. Everything runs on this computer.")}</p>
          <div className="stems-tabs" role="tablist" aria-label={t("Stems")}>
            {(
              [
                ["split", t("Split a song")],
                ["history", t("History")],
              ] as const
            ).map(([id, label]) => (
              <button
                key={id}
                id={`stems-tab-${id}`}
                role="tab"
                aria-selected={tab === id}
                aria-controls={`stems-panel-${id}`}
                tabIndex={tab === id ? 0 : -1}
                onClick={() => setTab(id)}
                onKeyDown={(e) => {
                  if (e.key === "ArrowRight" || e.key === "ArrowLeft") {
                    const next = tab === "split" ? "history" : "split";
                    setTab(next);
                    document.getElementById(`stems-tab-${next}`)?.focus();
                  }
                }}
              >
                {label}
                {id === "history" && stems.history.length > 0 && <em>{stems.history.length}</em>}
              </button>
            ))}
          </div>
        </div>
        <SplitPrism size={340} className="art-prism stems-hero" />
      </header>

      {tab === "history" ? (
        <div id="stems-panel-history" role="tabpanel" aria-labelledby="stems-tab-history">
          <StemsHistory
            items={stems.history}
            current={stems.set?.folder}
            busy={stems.running}
            onOpen={(folder) => void openFromHistory(folder)}
            onReveal={(folder) =>
              void call("stems_reveal", { path: folder }).catch((e) => notify(errorMessage(e), true))
            }
            onDelete={removeFromHistory}
            onStart={() => setTab("split")}
          />
        </div>
      ) : (
      <div className="stems-grid" id="stems-panel-split" role="tabpanel" aria-labelledby="stems-tab-split">
        <aside className="stems-side">
          {stems.status === null ? (
            <LoaderCircle className="spin" aria-label={t("Loading…")} />
          ) : installed ? (
            <Options
              stems={stems}
              path={stems.running ? stems.song : path}
              setPath={(p) => {
                setPath(p);
                stems.clear();
              }}
              chosen={chosen}
              setChosen={setChosen}
              leftover={leftover}
              setLeftover={setLeftover}
              hq={hq}
              setHq={setHq}
            />
          ) : (
            <InstallPanel stems={stems} />
          )}
        </aside>

        <section className="stems-main" aria-label={t("Stems")}>
          {stems.set && !stems.running ? (
            <Mixer stems={stems} notify={notify} />
          ) : (
            <GhostLanes
              names={ghost}
              job={stems.job}
              dropping={dropping && installed}
              installed={installed}
              onPick={() => void pick()}
            />
          )}
          {path && !stems.set && !stems.running && installed && (
            <p className="stems-ready">
              {t("Ready to split")}: <strong>{fileName(path)}</strong>
            </p>
          )}
        </section>
      </div>
      )}
    </div>
  );
}

export default StemsPage;
