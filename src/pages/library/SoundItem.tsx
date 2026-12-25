import { memo, useState } from "react";
import { ArrowUpRight, Check, Cloud, GripVertical, Heart, LoaderCircle, Pause, Play } from "lucide-react";
import { SoundActions, type Delivery } from "../../app/shell/SoundActions";
import { EqBars } from "../../components/art";
import { IconButton } from "../../components/ui/Primitives";
import { PackArt, Waveform } from "../../components/ui/Waveform";
import { cancelWarmSample, useSamplePlayback, warmSample } from "../../hooks/playback";
import type { Workspace } from "../../hooks/useWorkspace";
import { hasWaveform, waveformCoverage } from "../../hooks/waveforms";
import { time } from "../../lib/api";
import { t } from "../../lib/i18n";
import { instrumentArt } from "./instrumentArt";
import type { Sample } from "../../lib/types";

/** What a sound can do. One object for the whole list that never changes, so
    a row only draws again when something about its own sound changed. */
export interface ItemActions extends Pick<Workspace, "play" | "toggle" | "choose" | "favorite" | "openPack" | "fail">, Pick<Delivery, "prepare" | "drag"> {
  select: (sample: Sample) => void;
  filterTag: (tag: string) => void;
  details: (sample: Sample) => void;
  check: (id: string, on: boolean) => void;
  /** Moves the selection from this position: sounds forward or back, or whole lines. */
  move: (index: number, key: string) => void;
}

interface Props {
  layout: "row" | "card";
  checked: boolean;
  sample: Sample;
  /** Position in the whole result, from 0. */
  index: number;
  total: number;
  selected: boolean;
  busy: boolean;
  transfer: Delivery["transfers"][string] | undefined;
  actions: ItemActions;
}

/** One sound of the library. Rows and cards place the same controls, so they behave the same. */
export const SoundItem = memo(function SoundItem({
  layout,
  checked,
  sample: s,
  index,
  total,
  selected,
  busy,
  transfer,
  actions: on,
}: Props) {
  const audio = useSamplePlayback(s.id);
  const card = layout === "card";
  const warm = () => { if (s.source === "cloud") warmSample(s.id); };
  const receiving =
    transfer?.state === "downloading" ||
    transfer?.state === "verifying" ||
    transfer?.state === "preparing";
  // The check mark is drawn when an original arrives, not each time a row scrolls into view.
  const [arrived, setArrived] = useState(false);
  if (receiving && !arrived) setArrived(true);
  const fraction = (transfer?.received ?? 0) / Math.max(1, transfer?.total ?? 0);
  const bpm = s.bpm ? `${Math.round(s.bpm)} BPM` : "—";
  const length = s.duration > 0 ? time(s.duration) : "—";
  const cell = card ? undefined : "cell";
  const state = `${selected ? "selected" : ""} ${audio.playing ? "is-playing" : ""}`;
  const root = {
    "data-sample-id": s.id,
    onPointerEnter: warm,
    onPointerLeave: cancelWarmSample,
    onFocus: warm,
    onBlur: cancelWarmSample,
    onDoubleClick: () => void on.play(s),
  };

  const check = (
    <input
      type="checkbox"
      aria-label={`เลือก ${s.name}`}
      checked={checked}
      onChange={(e) => on.check(s.id, e.target.checked)}
      onDoubleClick={(e) => e.stopPropagation()}
    />
  );
  const play = (
    <button
      className="sample-play"
      onClick={() => void on.toggle(s)}
      aria-label={`${t(audio.playing ? "Pause" : "Preview")}: ${s.name}`}
    >
      {busy ? (
        <LoaderCircle size={16} className="spin" />
      ) : audio.playing ? (
        <>
          <EqBars size={16} className="eq-bars is-playing sample-play-eq" />
          <Pause size={16} fill="currentColor" className="sample-play-pause" />
        </>
      ) : (
        <Play size={16} fill="currentColor" />
      )}
    </button>
  );
  const name = (
    <button
      className="sample-select"
      onClick={() => on.choose(s)}
      onKeyDown={(e) => {
        if (e.key === "ArrowDown" || e.key === "ArrowUp" || (card && (e.key === "ArrowLeft" || e.key === "ArrowRight"))) {
          e.preventDefault();
          on.move(index, e.key);
        }
        if (e.code === "Space") {
          e.preventDefault();
          void on.toggle(s);
        }
      }}
    >
      <strong title={s.name}>{s.name}</strong>
      {!card && (
        <span className="sample-mobile-meta">
          {bpm}
          <i />
          {s.key ?? "—"}
        </span>
      )}
    </button>
  );
  const packLink = (
    <button
      className="sample-pack-link"
      title={s.pack}
      onClick={(e) => {
        e.stopPropagation();
        on.openPack(s.packId || s.pack);
      }}
      onDoubleClick={(e) => e.stopPropagation()}
    >
      <span>{s.pack}</span>
      <ArrowUpRight size={10} />
    </button>
  );
  const wave = (
    <div className="sample-wave" role={cell}>
      {hasWaveform(s) ? (
        <Waveform
          values={s.waveform}
          envelope={s.waveformV3?.peaks}
          lanes={s.waveformV3?.lanes}
          coverage={waveformCoverage(s, s.duration)}
          active={audio.playing}
          progress={audio.progress}
        />
      ) : (
        <span className="waveform-pending">
          {t(s.analysisState === "failed" ? "Preview unavailable · retry" : "Preparing waveform")}
        </span>
      )}
    </div>
  );
  const cloudState = (
    <span
      className={`sample-state ${s.ready ? "ready" : ""} ${arrived ? "arrived" : ""}`}
      role={cell ?? "img"}
      aria-label={t(receiving ? "Receiving original" : s.ready ? "Ready to drag" : "Original on cloud")}
      title={t(s.ready ? "Ready to drag" : "Original on cloud")}
    >
      {receiving ? <LoaderCircle className="spin" size={14} /> : s.ready ? <Check size={15} /> : <Cloud size={15} />}
    </span>
  );
  const actions = (
    <div className="row-actions" role={cell}>
      <IconButton
        label={`${t(s.favorite ? "Remove favorite" : "Favorite")}: ${s.name}`}
        className={`favorite ${s.favorite ? "is-favorite" : ""}`}
        aria-pressed={s.favorite}
        onClick={() => void on.favorite(s)}
      >
        <Heart size={15} fill={s.favorite ? "currentColor" : "none"} />
      </IconButton>
      <button
        className="drag-handle"
        aria-label={`${t("Drag into your DAW")}: ${s.name}`}
        title={t("Drag into your DAW")}
        aria-describedby="drag-help"
        onClick={(e) => {
          if (e.detail === 0) void on.prepare(s);
        }}
        onPointerDown={(e) => {
          if (e.button === 0) {
            e.preventDefault();
            on.select(s);
            void on.drag(s);
          }
        }}
      >
        <GripVertical size={18} />
      </button>
      <SoundActions sample={s} workspace={on} delivery={on} onDetails={on.details} />
    </div>
  );
  const progress = receiving && (
    <span
      className="row-transfer"
      role="progressbar"
      aria-label={t("Receiving original")}
      aria-valuenow={Math.round(fraction * 100)}
      aria-valuemin={0}
      aria-valuemax={100}
      style={{ transform: `scaleX(${Math.min(1, Math.max(0.03, fraction))})` }}
    />
  );

  if (card)
    return (
      <div className={`sample-card ${state}`} role="listitem" aria-setsize={total} aria-posinset={index + 1} {...root}>
        <div className="sample-card-face">
          <PackArt small name={s.pack} color={s.color} coverAssetId={s.coverAssetId} />
          <img className="sample-card-art" src={instrumentArt(s.instrument)} alt="" width={96} height={96} decoding="async" draggable={false} />
          <span className="sample-card-top">
            {check}
            {cloudState}
            <span className="sample-time">{length}</span>
          </span>
          {wave}
          {play}
        </div>
        <div className="sample-card-text">
          {name}
          {packLink}
        </div>
        <div className="sample-card-foot">
          <span className="sample-card-meta">
            <span>{s.key ?? "—"}</span>
            <span>{bpm}</span>
          </span>
          {actions}
        </div>
        {progress}
      </div>
    );
  return (
    <div className={`sample-row ${state}`} role="row" aria-rowindex={index + 2} aria-selected={selected} {...root}>
      <div className="sample-info" role="cell">
        {check}
        <PackArt small name={s.pack} color={s.color} coverAssetId={s.coverAssetId} />
        {play}
        <div className="sample-copy">
          {name}
          <div className="sample-origin">
            {packLink}
            <div className="sample-tags">
              {s.tags.filter((tag) => !tag.includes("/")).slice(0, 4).map((tag) => (
                <button
                  key={tag}
                  onClick={(e) => {
                    e.stopPropagation();
                    on.filterTag(tag);
                  }}
                >
                  {tag}
                </button>
              ))}
            </div>
          </div>
        </div>
      </div>
      {wave}
      <span className="sample-time" role="cell">{length}</span>
      <div className="sample-tonality" role="cell">
        <span>{s.key ?? "—"}</span>
        <small>{bpm}</small>
      </div>
      {cloudState}
      {actions}
      {progress}
    </div>
  );
});
