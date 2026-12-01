import { useEffect, useState } from "react";
import {
  CheckCircle2,
  Cloud,
  GripVertical,
  Heart,
  LoaderCircle,
  MoreHorizontal,
  Pause,
  Play,
  Repeat2,
  SkipBack,
  SkipForward,
  Volume2,
} from "lucide-react";
import { usePlayback, controlPlayback } from "../../hooks/playback";
import type { Workspace } from "../../hooks/useWorkspace";
import type { PlaybackIssue } from "../../lib/types";
import type { Delivery } from "./SoundActions";
import { t } from "../../lib/i18n";
import { bytes, time } from "../../lib/api";
import { hasWaveform, needsWaveform, prioritizeWaveforms, useWaveformDetail, useWaveformV4, waveformCoverage } from "../../hooks/waveforms";
import { PackArt, Waveform } from "../../components/ui/Waveform";
import { GlassPopover, IconButton } from "../../components/ui/Primitives";
import { Magnet } from "../../components/reactbits";
import { LogoMark } from "../../components/art";

const playbackMessages: Record<PlaybackIssue, string> = {
  output: "Audio output unavailable. Reconnect your device and play again.",
  auth: "Sign in from the account menu to listen.",
  access: "Your account cannot listen to this sound.",
  service: "Cloud listening is temporarily unavailable.",
  network: "Cannot connect to the listening service. Try again.",
  timeout: "Playback took too long. Try again.",
  media: "This audio file could not be played.",
  driveAuthorization: "Ask the owner to reconnect Google Drive.",
  sourceMissing: "The original file is missing from its source.",
  archiveNeedsIndex: "This ZIP changed and needs to be indexed again.",
  unknown: "Playback could not start. Try again.",
};

export function Player({ w, delivery }: { w: Workspace; delivery: Delivery }) {
  const status = usePlayback();
  const [volumeOpen, setVolumeOpen] = useState(false),
    [compactOpen, setCompactOpen] = useState(false);
  useEffect(() => {
    const close = () => {
      setVolumeOpen(false);
      setCompactOpen(false);
    };
    window.addEventListener("resize", close);
    return () => window.removeEventListener("resize", close);
  }, []);
  const sample = status.sampleId ? w.getSample(status.sampleId) : w.selected;
  const detail = useWaveformDetail(sample);
  // v4 exists once the lossless instant preview is derived; playback is then in
  // memory, so scrubbing can seek continuously while dragging.
  const v4 = useWaveformV4(sample);
  const waveform = detail?.waveform ?? sample?.waveformV3;
  const selectedWaveform = w.selected && needsWaveform(w.selected) ? w.selected.id : "";
  useEffect(() => {
    if (!selectedWaveform) return;
    const timer = setTimeout(() => prioritizeWaveforms([selectedWaveform], true), 160);
    return () => clearTimeout(timer);
  }, [selectedWaveform]);
  const duration = waveform && waveform.rate > 0 ? waveform.frames / waveform.rate : status.duration || sample?.duration || 0;
  const coverage = waveform ? 1 : waveformCoverage(sample, duration);
  const transfer = sample && delivery.transfers[sample.id];
  const receiving =
    transfer &&
    ["requesting", "downloading", "verifying", "preparing"].includes(
      transfer.state,
    );
  const control = (action: string, value?: number) =>
    void controlPlayback(action, value).catch(w.fail);
  const skip = (direction: number) => {
    if (!w.samples.length) return;
    const index = w.samples.findIndex((s) => s.id === sample?.id);
    void w.play(
      w.samples[
        (Math.max(index, 0) + direction + w.samples.length) % w.samples.length
      ],
    );
  };
  return (
    <div className="player-slot">
      <section className="player" aria-label={t("Audio player")} data-playing={status.playing}>
        <div className="player-track">
          {sample ? (
            <>
              <PackArt color={sample.color} small coverAssetId={sample.coverAssetId} />
              <div>
                <strong title={sample.name}>{sample.name}</strong>
                <small title={sample.pack}>
                  {receiving
                    ? `${t("Receiving original")} · ${bytes(transfer.received ?? 0)}`
                    : sample.pack}
                </small>
              </div>
            </>
          ) : (
            <>
              <span className="player-empty-art">
                <LogoMark size={26} />
              </span>
              <div>
                <strong>
                  {t(
                    status.sampleId
                      ? status.playing
                        ? "Preview playing"
                        : "Preview paused"
                      : "Find your next idea",
                  )}
                </strong>
                <small>
                  {t(
                    status.sampleId
                      ? "Select a sound to view its details"
                      : "Choose a sound to preview",
                  )}
                </small>
              </div>
            </>
          )}
        </div>
        <div className="player-transport">
          <IconButton
            label="Previous sound"
            disabled={!w.samples.length}
            onClick={() => skip(-1)}
          >
            <SkipBack size={18} fill="currentColor" />
          </IconButton>
          <Magnet padding={28} strength={5}>
          <button
            className="player-play"
            disabled={!sample && !status.sampleId}
            aria-label={t(status.error ? "Retry playback" : status.playing ? "Pause" : "Play")}
            onClick={() => status.errorKind === "timeout" && status.sampleId === sample?.id ? control("play") : (sample ? void w.toggle(sample) : control("toggle"))}
          >
            {w.busy && w.busy === sample?.id ? (
              <LoaderCircle size={23} className="spin" />
            ) : status.playing ? (
              <Pause size={23} fill="currentColor" />
            ) : (
              <Play size={23} fill="currentColor" />
            )}
          </button>
          </Magnet>
          <IconButton
            label="Next sound"
            disabled={!w.samples.length}
            onClick={() => skip(1)}
          >
            <SkipForward size={18} fill="currentColor" />
          </IconButton>
        </div>
        <div className="player-timeline">
          <Waveform
            large
            active={status.playing}
            values={hasWaveform(sample) ? sample?.waveform ?? [] : []}
            envelope={waveform?.peaks}
            lanes={waveform?.lanes}
            progress={duration ? status.position / duration : 0}
            coverage={coverage}
            duration={duration}
            onSeek={status.sampleId && duration > 0 ? (fraction) => control("seek", fraction * duration) : undefined}
            onScrub={v4 && status.sampleId && duration > 0 ? (fraction) => control("seek", fraction * duration) : undefined}
            level={v4?.detail}
          />
          <div>
            <span>{time(status.position)}</span>
            {status.state === "seeking" ? <span role="status">{t("Loading this position")}</span> :
              detail?.status === "unavailable" ? <span>{t("Waveform source unavailable")}</span> :
              sample && !waveform && !hasWaveform(sample) ? <span>{t("Preparing waveform")}</span> :
              coverage < 0.99 ? <span>{t("Waveform for beginning only")}</span> : null}
            <span>{time(duration)}</span>
          </div>
        </div>
        <span className={`vu-meter ${status.playing ? "is-playing" : ""}`} aria-hidden="true">
          <i /><i /><i /><i /><i />
        </span>
        <div className="player-options">
          <IconButton
            label="Loop preview"
            aria-pressed={status.looping}
            className={status.looping ? "active" : ""}
            onClick={() => control("loop", status.looping ? 0 : 1)}
          >
            <Repeat2 size={18} />
          </IconButton>
          <GlassPopover
            label="Volume"
            open={volumeOpen}
            onOpenChange={setVolumeOpen}
            className="volume-popover"
            trigger={
              <IconButton label="Volume">
                <Volume2 size={19} />
              </IconButton>
            }
          >
            <label className="volume-control">
              <Volume2 size={19} />
              <input
                type="range"
                min="0"
                max="1"
                step=".01"
                aria-label={t("Volume")}
                value={status.volume}
                onChange={(e) => control("volume", Number(e.target.value))}
              />
              <span>{Math.round(status.volume * 100)}%</span>
            </label>
          </GlassPopover>
          {sample && (
            <IconButton
              label={sample.favorite ? "Remove favorite" : "Favorite"}
              className={`player-favorite ${sample.favorite ? "is-favorite" : ""}`}
              aria-pressed={sample.favorite}
              onClick={() => void w.favorite(sample)}
            >
              <Heart
                size={17}
                fill={sample.favorite ? "currentColor" : "none"}
              />
            </IconButton>
          )}
        </div>
        <div className="player-compact-options">
          <GlassPopover
            label="Playback options"
            open={compactOpen}
            onOpenChange={setCompactOpen}
            trigger={
              <IconButton label="Playback options">
                <MoreHorizontal size={18} />
              </IconButton>
            }
          >
            <button
              className="compact-loop-option"
              aria-pressed={status.looping}
              onClick={() => control("loop", status.looping ? 0 : 1)}
            >
              <Repeat2 size={18} />
              {t("Loop preview")}
              {status.looping && <CheckCircle2 size={15} />}
            </button>
            <label className="volume-control">
              <Volume2 size={18} />
              <input
                type="range"
                min="0"
                max="1"
                step=".01"
                aria-label={t("Volume")}
                value={status.volume}
                onChange={(e) => control("volume", Number(e.target.value))}
              />
              <span>{Math.round(status.volume * 100)}%</span>
            </label>
          </GlassPopover>
        </div>
        <button
          className="player-drag"
          disabled={!sample}
          aria-label={t("Drag into your DAW")}
          aria-describedby="drag-help"
          onClick={(e) => {
            if (e.detail === 0 && sample) void delivery.prepare(sample);
          }}
          onPointerDown={(e) => {
            if (e.button === 0 && sample) {
              e.preventDefault();
              void delivery.drag(sample);
            }
          }}
        >
          <GripVertical size={19} />
          <span>{t("Drag to DAW")}</span>
        </button>
      </section>
      <div className="player-caption">
        {status.error ? (
          <span className="audio-error" role="alert">
            {t(playbackMessages[status.errorKind ?? "unknown"] ?? playbackMessages.unknown)}
          </span>
        ) : status.state === "connecting" || status.state === "buffering" ? (
          <span role="status">
            <LoaderCircle size={16} className="spin" aria-hidden="true" /> {t("Buffering audio")}
          </span>
        ) : (
          <span>
            {sample?.ready ? <CheckCircle2 size={11} /> : <Cloud size={11} />}{" "}
            {t(sample?.ready ? "Ready to drag" : "Preview first. Keep what you use.")}
          </span>
        )}
      </div>
    </div>
  );
}
