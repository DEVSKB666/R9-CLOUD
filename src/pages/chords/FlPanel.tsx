import { Check, Download, ExternalLink, LoaderCircle } from "lucide-react";
import { t } from "../../lib/i18n";
import { DawIcon } from "./DawShelf";
import type { Daw, FlScript } from "./useChords";

const STEPS = [
  "Open the piano roll of your bass and select the bass notes (nothing selected = the whole pattern).",
  "Tools > Scripts > R9 > R9 Bass to Chords.",
  "Turn Style, Spice and Variation: the piano roll previews the chords live. Press OK.",
  "The chords are selected: Ctrl+X, open your pad or keys channel, Ctrl+V.",
];

interface Props {
  fl: Daw | undefined;
  script: FlScript | null;
  scanning: boolean;
  onInstall: () => void;
  onOpen: (daw: Daw) => void;
}

/** Everything for using the chords inside FL Studio itself. */
export function FlPanel({ fl, script, scanning, onInstall, onOpen }: Props) {
  const canInstall = !!script && (script.flFound || script.installed);
  return (
    <div className="chords-fl">
      <section className="chords-fl-card">
        <div className="chords-fl-head">
          {fl ? <DawIcon daw={fl} size={52} /> : <span className="chords-fl-placeholder" />}
          <div>
            <h2>{t("R9 Bass to Chords for FL Studio")}</h2>
            <p>
              {scanning
                ? t("Looking for FL Studio…")
                : fl?.installed
                  ? `${t("Found")}: ${fl.path?.split(/[\\/]/).pop() ?? fl.name}`
                  : t("FL Studio was not found on this computer.")}
            </p>
          </div>
        </div>
        <p className="chords-fl-text">
          {t("A piano roll script that writes chords from the bass you select, with the same engine as this page. Live preview, chord names as markers, works offline.")}
        </p>
        <div className="chords-fl-actions">
          <button className={`button ${script?.upToDate ? "secondary" : "primary"}`} onClick={onInstall} disabled={!canInstall || script?.upToDate}>
            {script === null ? <LoaderCircle size={15} className="spin" /> : script.upToDate ? <Check size={15} /> : <Download size={15} />}
            {script?.upToDate ? t("Installed") : script?.installed ? t("Update script") : t("Install script")}
          </button>
          {fl?.installed && (
            <button className="button secondary" onClick={() => onOpen(fl)}>
              <ExternalLink size={15} />
              {t("Open FL Studio")}
            </button>
          )}
        </div>
        {script && !script.flFound && !script.installed && (
          <p className="chords-note">{t("FL Studio settings not found. Open FL Studio once, then come back.")}</p>
        )}
      </section>

      <section className="chords-fl-card">
        <h2>{t("How to use it in FL Studio")}</h2>
        <ol className="chords-steps">
          {STEPS.map((step) => (
            <li key={step}>{t(step)}</li>
          ))}
        </ol>
      </section>

      <section className="chords-fl-card is-quiet">
        <h2>{t("Auto link: bass in one pattern, chords in the next")}</h2>
        <p className="chords-fl-text">
          {t("Write the bass in Pattern 1 and FL Studio writes the chords into Pattern 2 by itself. It uses FL Studio's own scripting and is being tested with FL Studio 2026 now.")}
        </p>
        <span className="chords-badge">{t("In testing")}</span>
      </section>
    </div>
  );
}
