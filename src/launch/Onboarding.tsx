import { useState } from "react";
import { FolderOpen, HardDrive, Keyboard, Moon, Sparkles, Sun, Laptop } from "lucide-react";
import { call, bytes, isUiPreview } from "../lib/api";
import { applyPreferences, t } from "../lib/i18n";
import { useEffects, type EffectsChoice } from "../motion/EffectsProvider";
import type { Settings, Stats } from "../lib/types";
import { LanguagePicker } from "../components/LanguagePicker";

const ONBOARDED_KEY = "r9.onboarded.v1";

export function needsOnboarding() {
  // UI preview screenshots can skip setup with ?preview=1&onboarded=1.
  if (isUiPreview && new URLSearchParams(location.search).get("onboarded") === "1") return false;
  try {
    return localStorage.getItem(ONBOARDED_KEY) !== "1";
  } catch {
    return false;
  }
}

function markOnboarded() {
  try {
    localStorage.setItem(ONBOARDED_KEY, "1");
  } catch {
    /* storage unavailable: setup simply shows again next time */
  }
}

/** First-run setup: library location, preview cache, look & feel. Every step is optional. */
export function Onboarding({
  settings,
  stats,
  onDone,
}: {
  settings: Settings | null;
  stats: Stats | null;
  onDone: () => void;
}) {
  const [step, setStep] = useState(0);
  const [vault, setVault] = useState(stats?.vaultPath ?? "");
  const [cacheGb, setCacheGb] = useState(Math.max(2, settings?.cacheLimitGb ?? 8));
  const [theme, setTheme] = useState<Settings["theme"]>(settings?.theme ?? "dark");
  const [language, setLanguage] = useState<Settings["language"]>(settings?.language ?? "th");
  const { choice, setChoice } = useEffects();
  const [effects, setEffects] = useState<EffectsChoice>(choice);
  const [saving, setSaving] = useState(false);

  const finish = async () => {
    setSaving(true);
    try {
      if (settings) {
        const next = { ...settings, cacheLimitGb: cacheGb, theme, language };
        applyPreferences(next);
        // Never keep the user on this screen: the choice is applied already,
        // and saving finishes in the background if it is slow.
        await Promise.race([call("save_settings", { settings: next }), new Promise((r) => setTimeout(r, 3000))]);
      }
      setChoice(effects);
    } catch {
      /* settings can still be changed later in Settings */
    } finally {
      markOnboarded();
      onDone();
    }
  };

  const steps = [
    {
      icon: <HardDrive size={22} />,
      title: "Where should sounds for your DAW go?",
      body: "Previews stream instantly. When you drag a sound into your DAW, the original is saved here.",
      content: (
        <div className="onboard-field">
          <code title={vault}>{vault || "~/Music/R9 CLOUD"}</code>
          <button
            type="button"
            className="button secondary"
            onClick={async () => {
              const chosen = await call<string | null>("choose_vault_folder").catch(() => null);
              if (chosen) setVault(chosen);
            }}
          >
            <FolderOpen size={16} />
            {t("Choose folder")}
          </button>
        </div>
      ),
    },
    {
      icon: <Sparkles size={22} />,
      title: "Instant preview cache",
      body: "Sounds you hear are kept on this computer in full quality, so they play instantly and work offline.",
      content: (
        <div className="onboard-field">
          <input
            type="range"
            min={2}
            max={40}
            step={2}
            value={cacheGb}
            aria-label={t("Preview cache size")}
            onChange={(e) => setCacheGb(Number(e.target.value))}
          />
          <strong>{cacheGb} GB</strong>
          {stats && <small>{t("Using now")}: {bytes(stats.cacheBytes)}</small>}
        </div>
      ),
    },
    {
      icon: <Moon size={22} />,
      title: "Make it yours",
      body: "You can change all of this later in Settings.",
      content: (
        <div className="onboard-grid">
          <div role="group" aria-label={t("Theme")}>
            {([["dark", "Midnight", Moon], ["light", "Daylight", Sun], ["system", "System", Laptop]] as const).map(([id, label, Icon]) => (
              <button key={id} type="button" aria-pressed={theme === id} onClick={() => setTheme(id)}>
                <Icon size={15} />{t(label)}
              </button>
            ))}
          </div>
          <LanguagePicker value={language} onChange={setLanguage} />
          <div role="group" aria-label={t("Visual effects")}>
            {([["auto", "Automatic"], ["full", "Full"], ["reduced", "Calm"], ["off", "Off"]] as const).map(([id, label]) => (
              <button key={id} type="button" aria-pressed={effects === id} onClick={() => setEffects(id)}>{t(label)}</button>
            ))}
          </div>
          <p className="onboard-keys"><Keyboard size={15} /> Space {t("play/pause")} · ⌘K {t("search")} · ↑↓ {t("browse")} · {t("drag the waveform to scrub")}</p>
        </div>
      ),
    },
  ];
  const current = steps[step];
  const last = step === steps.length - 1;
  return (
    <div className="launch onboard" role="dialog" aria-modal="true" aria-label={t("Set up R9-CLOUD")}>
      <div className="launch-glow" aria-hidden="true" />
      <div className="launch-card onboard-card">
        <div className="onboard-progress" aria-hidden="true">
          {steps.map((_, i) => <i key={i} data-active={i <= step} />)}
        </div>
        <span className="onboard-icon">{current.icon}</span>
        <h2>{t(current.title)}</h2>
        <p>{t(current.body)}</p>
        {current.content}
        <div className="onboard-actions">
          <button type="button" className="text-button" onClick={() => { markOnboarded(); onDone(); }}>{t("Skip setup")}</button>
          <span />
          {step > 0 && <button type="button" className="button secondary" onClick={() => setStep(step - 1)}>{t("Back")}</button>}
          <button type="button" className="button primary" disabled={saving} onClick={() => (last ? void finish() : setStep(step + 1))}>
            {t(last ? "Start listening" : "Next")}
          </button>
        </div>
      </div>
    </div>
  );
}
