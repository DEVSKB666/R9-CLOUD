import { ArrowUpRight } from "lucide-react";
import { t } from "../../lib/i18n";
import type { Pack } from "../../hooks/useWorkspace";
import { PackArt } from "../../components/ui/Waveform";
import { TiltedCard } from "../../components/reactbits";

/** One sample pack tile; used by the Library, Sample packs and Artist pages. */
export function PackCard({
  pack,
  onOpen,
  compact = false,
}: {
  pack: Pack;
  onOpen: () => void;
  compact?: boolean;
}) {
  return (
    <button
      className={`pack-card ${compact ? "pack-card-compact" : ""}`}
      onClick={onOpen}
      title={pack.name}
    >
      {compact ? (
        <PackArt
          color={pack.color}
          name={pack.name}
          small
          coverAssetId={pack.coverAssetId}
        />
      ) : (
        <TiltedCard className="pack-tilt" rotateAmplitude={9}>
          <PackArt
            color={pack.color}
            name={pack.name}
            coverAssetId={pack.coverAssetId}
          />
        </TiltedCard>
      )}
      <span className="pack-caption">
        <strong>{pack.name}</strong>
        <small>
          {compact
            ? `${pack.count} ${t("sounds")}`
            : [pack.genre, `${pack.count} ${t("sounds")}`].filter(Boolean).join(" · ")}
        </small>
      </span>
      <span className="pack-open">
        <ArrowUpRight size={16} />
      </span>
    </button>
  );
}
