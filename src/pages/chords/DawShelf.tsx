import { Check, Download, ExternalLink, FolderOpen, GripVertical, Keyboard, LoaderCircle, RefreshCw, Save } from "lucide-react";
import { t } from "../../lib/i18n";
import type { Daw, FlScript } from "./useChords";

const MAC = typeof navigator !== "undefined" && /Mac/i.test(navigator.platform || navigator.userAgent);
/** FL Studio's piano roll shortcut for "Run last script again". */
export const FL_RERUN_KEYS = MAC ? "⌘ ⌥ Y" : "Ctrl Alt Y";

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
  fl: FlScript | null;
  ready: boolean;
  onOpen: (daw: Daw) => void;
  onInstallFl: () => void;
  onDragStart: () => void;
  onSave: () => void;
  onReveal: () => void;
  onRefresh: () => void;
}

function FlCard({ daw, fl, ready, onOpen, onInstallFl }: { daw: Daw; fl: FlScript | null; ready: boolean; onOpen: () => void; onInstallFl: () => void }) {
  const installed = !!fl?.upToDate;
  return (
    <li className="daw-card is-fl">
      <div className="daw-card-head">
        <DawIcon daw={daw} size={44} />
        <span>
          <strong>{daw.name}</strong>
          <small>{installed ? t("Script ready in the piano roll") : t("Write chords right inside the piano roll")}</small>
        </span>
      </div>
      {installed ? (
        <p className="daw-card-hint">
          <Keyboard size={15} />
          <span>
            {t("In the piano roll: Tools > Scripts > R9 Bass to Chords, then")} <kbd>{FL_RERUN_KEYS}</kbd> {t("runs it again.")}
          </span>
        </p>
      ) : null}
      <div className="daw-card-actions">
        {installed ? (
          <span className="daw-card-done">
            <Check size={15} />
            {t("Installed for you")}
          </span>
        ) : (
          <button className="button primary" onClick={onInstallFl} disabled={!fl || (!fl.flFound && !fl.installed)}>
            {fl === null ? <LoaderCircle size={15} className="spin" /> : <Download size={15} />}
            {fl?.installed ? t("Update script") : t("Add to FL Studio")}
          </button>
        )}
        <button className="button secondary" onClick={onOpen} disabled={!ready}>
          <ExternalLink size={15} />
          {t("Open chords")}
        </button>
      </div>
    </li>
  );
}

export function DawShelf({ daws, fl, ready, onOpen, onInstallFl, onDragStart, onSave, onReveal, onRefresh }: Props) {
  const installed = (daws ?? []).filter((d) => d.installed);
  const others = (daws ?? []).filter((d) => !d.installed);
  return (
    <div className="chords-send">
      <div className="chords-send-row">
        <button
          className="chords-handle"
          disabled={!ready}
          onPointerDown={(e) => {
            if (e.button === 0 && ready) onDragStart();
          }}
          aria-label={t("Drag the chords MIDI into any DAW")}
        >
          <GripVertical size={20} />
          <span>
            <strong>{t("Drag the chords into a track")}</strong>
            <small>{ready ? t("Works with every DAW: hold and drop on a track") : t("Preparing the MIDI file…")}</small>
          </span>
          {!ready && <LoaderCircle size={16} className="spin" />}
        </button>
        <div className="chords-send-files">
          <button className="button secondary" onClick={onSave} disabled={!ready}>
            <Save size={15} />
            {t("Save .mid")}
          </button>
          <button className="button secondary" onClick={onReveal} disabled={!ready}>
            <FolderOpen size={15} />
            {t("Show file")}
          </button>
          <button className="icon-button chords-refresh" onClick={onRefresh} aria-label={t("Look for DAWs again")} title={t("Look for DAWs again")}>
            <RefreshCw size={15} />
          </button>
        </div>
      </div>

      {daws === null ? (
        <p className="chords-note">
          <LoaderCircle size={14} className="spin" /> {t("Looking for DAWs on this computer…")}
        </p>
      ) : installed.length === 0 ? (
        <p className="chords-note">{t("No DAW found on this computer. Drag the MIDI or save it, then import it in your DAW.")}</p>
      ) : (
        <ul className="daw-cards">
          {installed.map((daw) =>
            daw.id === "fl-studio" ? (
              <FlCard key={daw.id} daw={daw} fl={fl} ready={ready} onOpen={() => onOpen(daw)} onInstallFl={onInstallFl} />
            ) : (
              <li key={daw.id} className="daw-card">
                <div className="daw-card-head">
                  <DawIcon daw={daw} size={44} />
                  <span>
                    <strong>{daw.name}</strong>
                    <small>{daw.opensMidi ? t("Opens the chords as MIDI") : t("Opens the app; drag the chords into a track")}</small>
                  </span>
                </div>
                <div className="daw-card-actions">
                  <button className="button secondary" onClick={() => onOpen(daw)} disabled={daw.opensMidi && !ready}>
                    <ExternalLink size={15} />
                    {daw.opensMidi ? t("Open chords") : t("Open")} {daw.opensMidi ? "" : daw.name}
                  </button>
                </div>
              </li>
            ),
          )}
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
    </div>
  );
}
