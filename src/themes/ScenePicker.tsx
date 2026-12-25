import { Palette, Volume2, VolumeX } from "lucide-react";
import { GlassPopover, IconButton } from "../components/ui/Primitives";
import { t } from "../lib/i18n";
import { SCENES, setScene, useScene } from "./scenes";

/** Every scene as a small picture, and the switch for its sound. */
export function SceneOptions() {
  const { choice, scene, sound, volume } = useScene();
  return (
    <div className="scene-options">
      <button type="button" className="scene-auto" aria-pressed={choice === "auto"} onClick={() => setScene({ choice: "auto" })}>
        <strong>{t("Follow the festivals")}</strong>
        <small>{t("The evening sea, and each festival in its season.")}</small>
      </button>
      <div className="scene-grid">
        {SCENES.map((s) => (
          <button type="button" key={s.id} aria-pressed={choice === s.id} data-current={scene === s.id} onClick={() => setScene({ choice: s.id })}>
            <i data-swatch={s.id} aria-hidden="true" />
            {t(s.name)}
          </button>
        ))}
      </div>
      <div className="scene-sound">
        <button type="button" role="switch" aria-checked={sound} onClick={() => setScene({ sound: !sound })}>
          {sound ? <Volume2 size={17} /> : <VolumeX size={17} />}
          {t("Ambient sound")}
        </button>
        <input
          type="range"
          min={0}
          max={1}
          step={0.05}
          value={volume}
          disabled={!sound}
          aria-label={t("Ambient sound volume")}
          onChange={(e) => setScene({ volume: Number(e.target.value) })}
        />
      </div>
      <p>{t("It goes quiet while a sound plays, or while you work in another app.")}</p>
    </div>
  );
}

export function ScenePicker() {
  return (
    <GlassPopover label="Theme" className="scene-popover" trigger={<IconButton label="Theme"><Palette size={18} /></IconButton>}>
      <SceneOptions />
    </GlassPopover>
  );
}
