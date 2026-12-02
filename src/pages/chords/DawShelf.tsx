import { ExternalLink, FolderOpen, GripVertical, LoaderCircle, RefreshCw, Save } from "lucide-react";
import { t } from "../../lib/i18n";
import type { Daw } from "./useChords";

/** For DAWs that are not installed (or whose icon could not be read): a
 *  neutral monogram drawn here, never a copy of the brand's logo. */
export function DawMonogram({ name, size = 40 }: { name: string; size?: number }) {
  const letters = name
    .split(/\s+/)
    .map((w) => w[0])
    .join("")
    .slice(0, 2)
    .toUpperCase();
  return (
    <svg className="daw-monogram" viewBox="0 0 48 48" width={size} height={size} aria-hidden="true">
      <rect x="1" y="1" width="46" height="46" rx="12" />
      <path d="M9 35h4v-6h4v9h4v-14h4v10h4v-6h4v8h4" />
      <text x="24" y="21" textAnchor="middle">
        {letters}
      </text>
    </svg>
  );
}

export function DawIcon({ daw, size = 40 }: { daw: Daw; size?: number }) {
  return daw.icon ? (
    <img className="daw-icon" src={daw.icon} alt="" width={size} height={size} draggable={false} />
  ) : (
    <DawMonogram name={daw.name} size={size} />
  );
}

interface Props {
  daws: Daw[] | null;
  ready: boolean;
  onOpen: (daw: Daw) => void;
  onDragStart: () => void;
  onSave: () => void;
  onReveal: () => void;
  onRefresh: () => void;
}

export function DawShelf({ daws, ready, onOpen, onDragStart, onSave, onReveal, onRefresh }: Props) {
  const installed = (daws ?? []).filter((d) => d.installed);
  const others = (daws ?? []).filter((d) => !d.installed);
  return (
    <section className="chords-send" aria-labelledby="chords-send-title">
      <div className="chords-send-head">
        <h2 id="chords-send-title">{t("Send to your DAW")}</h2>
        <button className="icon-button chords-refresh" onClick={onRefresh} aria-label={t("Look for DAWs again")} title={t("Look for DAWs again")}>
          <RefreshCw size={15} />
        </button>
      </div>

      <div className="chords-send-row">
        <button
          className="chords-handle"
          disabled={!ready}
          onPointerDown={(e) => {
            if (e.button === 0 && ready) onDragStart();
          }}
          aria-label={t("Drag the chords MIDI into any DAW")}
        >
          <GripVertical size={18} />
          <span>
            <strong>{t("Drag the chords into a track")}</strong>
            <small>{ready ? t("Works with every DAW: hold and drop on a track") : t("Preparing the MIDI file…")}</small>
          </span>
          {!ready && <LoaderCircle size={16} className="spin" />}
        </button>
        <button className="button secondary" onClick={onSave} disabled={!ready}>
          <Save size={15} />
          {t("Save .mid")}
        </button>
        <button className="button secondary" onClick={onReveal} disabled={!ready}>
          <FolderOpen size={15} />
          {t("Show file")}
        </button>
      </div>

      {daws === null ? (
        <p className="chords-note">
          <LoaderCircle size={14} className="spin" /> {t("Looking for DAWs on this computer…")}
        </p>
      ) : installed.length === 0 ? (
        <p className="chords-note">{t("No DAW found on this computer. Drag the MIDI or save it, then import it in your DAW.")}</p>
      ) : (
        <ul className="daw-tiles">
          {installed.map((daw) => (
            <li key={daw.id}>
              <button className="daw-tile" onClick={() => onOpen(daw)} disabled={daw.opensMidi && !ready}>
                <DawIcon daw={daw} />
                <span>
                  <strong>{daw.name}</strong>
                  <small>{daw.opensMidi ? t("Open the chords here") : t("Open, then drag the chords in")}</small>
                </span>
                <ExternalLink size={14} className="daw-tile-go" />
              </button>
            </li>
          ))}
        </ul>
      )}

      {others.length > 0 && (
        <details className="daw-others">
          <summary>
            {t("Also works with")} {others.map((d) => d.name).join(", ")}
          </summary>
          <ul>
            {others.map((daw) => (
              <li key={daw.id}>
                <DawMonogram name={daw.name} size={28} />
                <span>{daw.name}</span>
                <small>{t("Not installed")}</small>
              </li>
            ))}
          </ul>
        </details>
      )}
    </section>
  );
}
