import { t } from "../../lib/i18n";
import { INSTRUMENTS, instrumentArt } from "./instrumentArt";

/** Instruments as pictures: one click filters the library, a second click clears it.
    Always the same tiles, so nothing moves while the counts load. */
export function InstrumentShelf({ counts, value, onPick }: {
  /** Sounds per instrument, or null while they are unknown. */
  counts: Record<string, number> | null;
  value: string | undefined;
  onPick: (instrument: string | undefined) => void;
}) {
  return (
    <div className="instrument-shelf" role="group" aria-label={t("Instruments")}>
      {INSTRUMENTS.map((name) => {
        const count = counts?.[name];
        const pressed = value === name;
        return (
          <button
            key={name}
            type="button"
            aria-pressed={pressed}
            disabled={!!counts && !count && !pressed}
            onClick={() => onPick(pressed ? undefined : name)}
          >
            <span>
              <strong>{t(name)}</strong>
              <small>{count === undefined ? "\u00a0" : count.toLocaleString()}</small>
            </span>
            <img src={instrumentArt(name)} alt="" width={44} height={44} decoding="async" draggable={false} />
          </button>
        );
      })}
    </div>
  );
}
