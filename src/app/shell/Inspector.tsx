import { SimilarSounds } from "./SimilarSounds";
import {
  CheckCircle2,
  Cloud,
  Download,
  ExternalLink,
  GripVertical,
  Heart,
  Pause,
  Play,
  X,
} from "lucide-react";
import { t } from "../../lib/i18n";
import { bytes, call, time } from "../../lib/api";
import { PackArt, Waveform } from "../../components/ui/Waveform";
import { useSamplePlayback } from "../../hooks/playback";
import { hasWaveform, useWaveformDetail, waveformCoverage } from "../../hooks/waveforms";
import type { Workspace } from "../../hooks/useWorkspace";
import type { Sample } from "../../lib/types";
import { GlassButton } from "../../components/glassyui/glass-button";
import { IconButton } from "../../components/ui/Primitives";
import type { Delivery } from "./SoundActions";
export function Inspector({
  sample: s,
  w,
  delivery,
  onClose,
  inline = false,
}: {
  sample: Sample;
  w: Workspace;
  delivery: Delivery;
  onClose: () => void;
  inline?: boolean;
}) {
  const audio = useSamplePlayback(s.id);
  const detail = useWaveformDetail(s);
  const waveform = detail?.waveform ?? s.waveformV3;
  const duration = waveform && waveform.rate > 0 ? waveform.frames / waveform.rate : s.duration;
  return (
    <section className="inspector-content" aria-label={t("Sound details")}>
      {inline && (
        <div className="inspector-heading">
          <h2>{t("Sound details")}</h2>
          <IconButton label="Close details" onClick={onClose}>
            <X size={17} />
          </IconButton>
        </div>
      )}
      <PackArt color={s.color} name={s.pack} coverAssetId={s.coverAssetId} />
      <div className="inspector-title">
        <div>
          <h2>{s.name}</h2>
          <button
            className="text-button"
            onClick={() => {
              w.openPack(s.packId || s.pack);
              onClose();
            }}
          >
            {s.pack}
          </button>
        </div>
        <IconButton
          label={s.favorite ? "Remove favorite" : "Favorite"}
          className={s.favorite ? "is-favorite" : ""}
          aria-pressed={s.favorite}
          onClick={() => void w.favorite(s)}
        >
          <Heart size={19} fill={s.favorite ? "currentColor" : "none"} />
        </IconButton>
      </div>
      <span className={`availability ${s.ready ? "ready" : ""}`}>
        {s.ready ? <CheckCircle2 size={14} /> : <Cloud size={14} />}{" "}
        {t(s.ready ? "Ready to drag" : "Original on cloud")}
      </span>
      <div className="inspector-wave">
        <Waveform
          large
          values={hasWaveform(s) ? s.waveform : []}
          envelope={waveform?.peaks}
          lanes={waveform?.lanes}
          coverage={waveform ? 1 : waveformCoverage(s, duration)}
          active={audio.playing}
          progress={audio.progress}
          duration={duration}
        />
        <span>{duration > 0 ? time(duration) : t("Duration pending")}</span>
        {!waveform && !hasWaveform(s) && (
          <small className="muted-text">
            {t(
              detail?.status === "unavailable"
                ? "Waveform source unavailable"
                : s.analysisState === "failed"
                  ? "Preview unavailable · retry"
                  : "Preparing waveform",
            )}
          </small>
        )}
      </div>
      <div className="inspector-controls">
        <GlassButton
          lens={false}
          className="button secondary"
          onClick={() => void w.toggle(s)}
        >
          {audio.playing ? <Pause size={15} /> : <Play size={15} />}{" "}
          {t(audio.playing ? "Pause" : "Preview")}
        </GlassButton>
        <button
          className="button primary"
          aria-describedby="drag-help"
          onClick={(e) => {
            if (e.detail === 0) void delivery.prepare(s);
          }}
          onPointerDown={(e) => {
            if (e.button === 0) {
              e.preventDefault();
              void delivery.drag(s);
            }
          }}
        >
          <GripVertical size={17} />
          {t("Drag to DAW")}
        </button>
      </div>
      <dl className="sample-properties">
        {[
          ["BPM", s.bpm ? Math.round(s.bpm) : "—"],
          ["Key", s.key ?? "—"],
          ["Type", t(s.kind)],
          ["Instrument", t(s.instrument)],
          [
            "Sample rate",
            s.sampleRate ? `${(s.sampleRate / 1000).toFixed(1)} kHz` : "—",
          ],
          ["Size", bytes(s.bytes)],
        ].map(([label, value]) => (
          <div key={label}>
            <dt>{t(String(label))}</dt>
            <dd>{value}</dd>
          </div>
        ))}
      </dl>
      {s.tags.length > 0 && (
        <div className="inspector-tags">
          <h3>{t("Tags")}</h3>
          <div>
            {s.tags.map((tag) => (
              <button
                key={tag}
                onClick={() => {
                  w.searchFor(tag);
                  onClose();
                }}
              >
                {tag}
              </button>
            ))}
          </div>
        </div>
      )}
      <div className="inspector-footer">
        <button
          className="text-button"
          disabled={delivery.preparing === s.id}
          onClick={() => void delivery.prepare(s)}
        >
          <Download size={15} />
          {t("Prepare original")}
        </button>
        {s.ready && (
          <button
            className="text-button"
            onClick={() =>
              void call("reveal_sample", { id: s.id }).catch(w.fail)
            }
          >
            <ExternalLink size={15} />
            {t("Show in Finder")}
          </button>
        )}
        <p>
          {t("Files you use stay in your permanent library, even offline.")}
        </p>
      </div>
      {s.source === "cloud" && <SimilarSounds sample={s} w={w} />}
    </section>
  );
}
