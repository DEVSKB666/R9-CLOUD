import { useEffect, useId, useRef, useState } from "react";
import { Sun, Moon, Laptop, Cloud, HardDrive, ShieldCheck, FolderOpen, LoaderCircle, Server, KeyRound, LogOut, CheckCircle2, Palette, UserRound, Info, Sparkles, ExternalLink } from "lucide-react";
import { ArrowUpCircle } from "lucide-react";
import { UpdatesPanel } from "./UpdatesPanel";
import { isTauri } from "@tauri-apps/api/core";
import { getVersion } from "@tauri-apps/api/app";
import { useEffects, type EffectsChoice } from "../../motion/EffectsProvider";
import { GlassButton } from "../../components/glassyui/glass-button";
import { t, applyPreferences } from "../../lib/i18n";
import { call, bytes, errorMessage, openAdminWeb } from "../../lib/api";
import type { Settings, Session, Stats } from "../../lib/types";
import { Heading, Panel, TabUnderline, Toggle } from "../../components/ui/PageSections";

type Notify = (message: string, error?: boolean) => void;
function EffectsSetting() {
  const { choice, setChoice, webgl } = useEffects();
  const options: [EffectsChoice, string, string][] = [
    ["auto", "Automatic", "Follows Reduce motion"],
    ["full", "Full", "Aurora, sparks and tilt"],
    ["reduced", "Calm", "Short fades only"],
    ["off", "Off", "No decorative motion"],
  ];
  return <div className="form-field">
    {t("Visual effects")}
    <div className="effects-choice" role="group" aria-label={t("Visual effects")}>
      {options.map(([id, label, hint]) => <button key={id} type="button" aria-pressed={choice === id}
        disabled={!webgl && id !== "off" && id !== "auto"} onClick={() => setChoice(id)}>
        <strong>{t(label)}</strong><small>{t(hint)}</small>
      </button>)}
    </div>
  </div>;
}
export function SettingsPage({
  notify,
  supportEmail,
  stats,
  session,
  onSignIn,
  refreshSession,
  refresh,
}: {
  notify: Notify;
  supportEmail?: string;
  stats: Stats;
  session: Session;
  onSignIn: () => void;
  refreshSession: () => Promise<void>;
  refresh: () => Promise<void>;
}) {
  const [tab, setTab] = useState("appearance"),
    [settings, setSettings] = useState<Settings | null>(null),
    [busy, setBusy] = useState(false);
  const persistedSettings = useRef<Settings | null>(null);
  const fieldId = useId();
  useEffect(() => {
    void call<Settings>("get_settings")
      .then((next) => {
        persistedSettings.current = next;
        setSettings(next);
      })
      .catch((e) => notify(errorMessage(e), true));
  }, [notify]);
  async function save(next: Settings, changedKeys: (keyof Settings)[]) {
    setBusy(true);
    try {
      await call("save_settings", { settings: next });
      const before = persistedSettings.current;
      persistedSettings.current = next;
      const savedFields = Object.fromEntries(
        changedKeys.map((key) => [key, next[key]]),
      );
      setSettings((current) =>
        current ? { ...current, ...savedFields } : next,
      );
      applyPreferences(next);
      const connectionChanged =
        next.apiUrl !== before?.apiUrl ||
        next.supabaseUrl !== before?.supabaseUrl ||
        next.supabaseAnonKey !== before?.supabaseAnonKey;
      if (connectionChanged) await refreshSession();
      if (next.showDemoSounds !== before?.showDemoSounds) await refresh();
      notify("Settings saved.");
    } catch (e) {
      notify(errorMessage(e), true);
    } finally {
      setBusy(false);
    }
  }
  const preference = (
    key: keyof Settings,
    value: string | number | boolean,
  ) => {
    if (settings && !busy)
      void save({ ...(persistedSettings.current ?? settings), [key]: value }, [
        key,
      ]);
  };
  const saveFields = (keys: (keyof Settings)[]) => {
    if (!settings || busy) return;
    const draft = Object.fromEntries(keys.map((key) => [key, settings[key]]));
    void save({ ...(persistedSettings.current ?? settings), ...draft }, keys);
  };
  useEffect(() => {
    if (tab === "connections" && session.role !== "owner") setTab("appearance");
  }, [tab, session.role]);
  const field = (key: keyof Settings, value: string | number) =>
    setSettings((s) => (s ? { ...s, [key]: value } : s));
  return (
    <>
      <Heading
        eyebrow="MAKE IT YOURS"
        title="Your workspace"
        subtitle="A thoughtful home for your sounds, your storage, and your account."
      />
      <div className="settings-layout">
      <nav className="settings-nav" aria-label={t("Settings sections")}>
        {SECTIONS.filter(([id]) => id !== "connections" || session.role === "owner").map(([id, label, hint, Icon]) => (
          <button
            type="button"
            className={tab === id ? "active" : ""}
            aria-current={tab === id ? "page" : undefined}
            aria-label={t(label)}
            key={id}
            onClick={() => setTab(id)}
          >
            <span className="settings-nav-icon" aria-hidden><Icon size={17} /></span>
            <span className="settings-nav-text" aria-hidden>
              <strong>{t(label)}</strong>
              <small>{t(hint)}</small>
            </span>
            <TabUnderline active={tab === id} id="settings-tab" />
          </button>
        ))}
      </nav>
      <div className="settings-content">
      {!settings ? (
        <LoaderCircle className="spin" />
      ) : (
        <>
          {tab === "appearance" && (
            <div className="settings-panel">
              <Panel
                icon={<Sun size={20} />}
                title="Appearance"
                subtitle="A little more you. Make your workspace feel right."
              >
                <div className="theme-grid">
                  {(
                    [
                      { id: "dark", label: "Midnight", Icon: Moon },
                      { id: "light", label: "Daylight", Icon: Sun },
                      { id: "system", label: "System", Icon: Laptop },
                    ] as const
                  ).map(({ id, label, Icon }) => (
                    <button
                      key={id}
                      className={`theme-option ${settings.theme === id ? "selected" : ""}`}
                      disabled={busy}
                      onClick={() => preference("theme", id)}
                    >
                      <span className={`theme-preview ${id}`}>
                        <i />
                        <i />
                        <i />
                      </span>
                      <span>
                        <Icon size={15} />
                        {t(label)}
                        {settings.theme === id && <CheckCircle2 size={14} />}
                      </span>
                    </button>
                  ))}
                </div>
                <div className="form-grid">
                  <label className="form-field">
                    {t("Language")}
                    <select
                      disabled={busy}
                      value={settings.language}
                      onChange={(e) => preference("language", e.target.value)}
                    >
                      <option value="th">ไทย</option>
                      <option value="en">English</option>
                    </select>
                  </label>
                  <label className="form-field">
                    {t("List density")}
                    <select
                      disabled={busy}
                      value={settings.density}
                      onChange={(e) => preference("density", e.target.value)}
                    >
                      <option value="comfortable">{t("Comfortable")}</option>
                      <option value="compact">{t("Compact")}</option>
                    </select>
                  </label>
                  <label className="form-field">
                    {t("Text size")}
                    <select
                      disabled={busy}
                      value={settings.textScale}
                      onChange={(e) =>
                        preference("textScale", Number(e.target.value))
                      }
                    >
                      {[90, 100, 110, 120].map((n) => (
                        <option key={n} value={n}>
                          {n}%
                        </option>
                      ))}
                    </select>
                  </label>
                </div>
                <EffectsSetting />
                <Toggle
                  label="Reduce motion"
                  checked={settings.reduceMotion}
                  disabled={busy}
                  onChange={(v) => preference("reduceMotion", v)}
                />
                <Toggle
                  label="Reduce transparency"
                  checked={settings.reduceTransparency}
                  disabled={busy}
                  onChange={(v) => preference("reduceTransparency", v)}
                />
                <Toggle
                  label="Preview on selection"
                  checked={settings.autoplay}
                  disabled={busy}
                  onChange={(v) => preference("autoplay", v)}
                />
                <Toggle
                  label="Keyboard shortcuts"
                  checked={settings.keyboardShortcuts}
                  disabled={busy}
                  onChange={(v) => preference("keyboardShortcuts", v)}
                />
                <Toggle
                  label="Show original demo sounds"
                  checked={settings.showDemoSounds}
                  disabled={busy}
                  onChange={(v) => preference("showDemoSounds", v)}
                />
              </Panel>
            </div>
          )}
          {tab === "storage" && (
            <div className="settings-panel">
              <Panel
                icon={<HardDrive size={20} />}
                title="Permanent DAW library"
                subtitle="Files you use stay here, even after clearing previews or signing out."
              >
                <div className="folder-location">
                  <FolderOpen size={17} />
                  <code>{stats.vaultPath}</code>
                </div>
                <div className="detail-row">
                  <span>{t("Used by DAW files")}</span>
                  <strong>{bytes(stats.vaultBytes)}</strong>
                </div>
                <div className="detail-row">
                  <span>{t("Temporary transfers")}</span>
                  <strong>{bytes(stats.stagingBytes ?? 0)}</strong>
                </div>
                <div className="detail-row">
                  <span>{t("Free space")}</span>
                  <strong>{bytes(stats.freeBytes)}</strong>
                </div>
                <div className="panel-footer">
                  <span className="muted-text">
                    {t(
                      "New files can use an external drive. Existing files stay in place.",
                    )}
                  </span>
                  <GlassButton
                    className="button secondary"
                    lens={false}
                    onClick={() =>
                      void call<string | null>("choose_vault_folder")
                        .then((p) => {
                          if (p) {
                            notify(
                              "Storage updated. Existing DAW files stay in place.",
                            );
                            void refresh();
                          }
                        })
                        .catch((e) => notify(errorMessage(e), true))
                    }
                  >
                    {t("Choose storage")}
                  </GlassButton>
                </div>
              </Panel>
              <Panel
                icon={<Cloud size={20} />}
                title="Preview cache"
                subtitle="Small previews are temporary. Originals are received only when you use them."
              >
                <div className="form-grid">
                  <label className="form-field">
                    {t("Cache limit (GB)")}
                    <input
                      type="number"
                      min="1"
                      max="64"
                      value={settings.cacheLimitGb}
                      onChange={(e) =>
                        field("cacheLimitGb", Number(e.target.value))
                      }
                    />
                  </label>
                  <label className="form-field">
                    {t("Keep free (GB)")}
                    <input
                      type="number"
                      min="5"
                      max="100"
                      value={settings.minFreeGb}
                      onChange={(e) =>
                        field("minFreeGb", Number(e.target.value))
                      }
                    />
                  </label>
                </div>
                <div className="panel-footer">
                  <span className="muted-text">
                    {bytes(stats.cacheBytes)} {t("in preview cache")}
                  </span>
                  <GlassButton
                    className="button secondary"
                    lens={false}
                    onClick={() =>
                      void call<number>("clear_preview_cache")
                        .then(() => {
                          notify(
                            "Preview cache cleared. Your DAW files are safe.",
                          );
                          void refresh();
                        })
                        .catch((e) => notify(errorMessage(e), true))
                    }
                  >
                    {t("Clear preview cache")}
                  </GlassButton>
                  <GlassButton
                    className="button primary"
                    variant="prominent"
                    disabled={busy}
                    lens={false}
                    onClick={() => saveFields(["cacheLimitGb", "minFreeGb"])}
                  >
                    {t("Save settings")}
                  </GlassButton>
                </div>
              </Panel>
              <GlassButton
                className="button secondary"
                lens={false}
                onClick={() =>
                  void call<string>("backup_library")
                    .then((p) => notify(`${t("Catalog backup saved")}: ${p}`))
                    .catch((e) => notify(errorMessage(e), true))
                }
              >
                {t("Back up catalog")}
              </GlassButton>
            </div>
          )}
          {tab === "connections" && session.role === "owner" && (
            <div className="settings-panel">
              <Panel
                icon={<Server size={20} />}
                title="Workspace connection"
                subtitle="The Owner manages Google Drive on the server."
              >
                <label className="form-field">
                  <span id={`${fieldId}-api-label`}>{t("API URL")}</span>
                  <input
                    aria-labelledby={`${fieldId}-api-label`}
                    aria-describedby={`${fieldId}-api-hint`}
                    value={settings.apiUrl}
                    onChange={(e) => field("apiUrl", e.target.value)}
                    placeholder="https://api.your-domain.com"
                  />
                  <small id={`${fieldId}-api-hint`}>
                    {t(
                      "HTTPS is required outside local development. Changing the server signs out this device.",
                    )}
                  </small>
                </label>
                <div className="panel-footer">
                  <span />
                  <GlassButton
                    className="button primary"
                    variant="prominent"
                    lens={false}
                    disabled={busy}
                    onClick={() =>
                      saveFields(["apiUrl"])
                    }
                  >
                    {busy && <LoaderCircle size={14} className="spin" />}
                    {t("Save connection")}
                  </GlassButton>
                </div>
              </Panel>
            </div>
          )}
          {tab === "account" && (
            <div className="settings-panel">
              <Panel
                icon={<ShieldCheck size={20} />}
                title="Your account"
                subtitle={session.email ?? t("Sign in to your workspace.")}
              >
                <div className="detail-row">
                  <span>{t("Access")}</span>
                  <strong>
                    {t(
                      session.authenticated
                        ? session.isOwner
                          ? "Owner account"
                          : session.accessStatus === "pending"
                            ? "Awaiting approval"
                            : "Customer account"
                        : "Local mode",
                    )}
                  </strong>
                </div>
                <div className="detail-row"><span>{t("Account role")}</span>
                  <strong>{t(session.role === "owner" ? "Owner account" : session.role === "customer" ? "Customer account" : "Local mode")}</strong>
                </div>
                {supportEmail && <div className="detail-row"><span>{t("Support email")}</span><strong>{supportEmail}</strong></div>}
                <div className="panel-footer">
                  <span className="muted-text">
                    {t(
                      "Local sounds and DAW files remain available after sign-out.",
                    )}
                  </span>
                  <GlassButton
                    className="button secondary"
                    lens={false}
                    onClick={() =>
                      session.authenticated
                        ? void call("sign_out")
                            .then(() => {
                              void refreshSession();
                              notify(
                                "Signed out. Your local library is still available.",
                              );
                            })
                            .catch((e) => notify(errorMessage(e), true))
                        : onSignIn()
                    }
                  >
                    {session.authenticated ? (
                      <LogOut size={15} />
                    ) : (
                      <KeyRound size={15} />
                    )}{" "}
                    {t(session.authenticated ? "Sign out" : "Sign in")}
                  </GlassButton>
                </div>
              </Panel>
            </div>
          )}
          {tab === "updates" && <UpdatesPanel />}
          {tab === "about" && <AboutPanel isOwner={session.role === "owner"} supportEmail={supportEmail} />}
        </>
      )}
      </div>
      </div>
    </>
  );
}

const SECTIONS = [
  ["appearance", "Appearance", "Theme, language and motion", Palette],
  ["storage", "Storage", "DAW library and preview cache", HardDrive],
  ["connections", "Connections", "Server and Google Drive", Cloud],
  ["account", "Account", "Sign-in and access", UserRound],
  ["updates", "Updates", "Version and release channel", ArrowUpCircle],
  ["about", "About", "Version, AI and support", Info],
] as const;

/** Version, what the AI does for the user, and where to get help. */
function AboutPanel({ isOwner, supportEmail }: { isOwner: boolean; supportEmail?: string }) {
  const [version, setVersion] = useState("");
  useEffect(() => {
    if (isTauri()) void getVersion().then(setVersion).catch(() => {});
  }, []);
  return (
    <div className="settings-panel">
      <Panel icon={<Info size={20} />} title="About R9-CLOUD" subtitle="Your sounds, ready in your DAW.">
        {version && <div className="detail-row"><span>{t("Version")}</span><strong>{version}</strong></div>}
        {supportEmail && <div className="detail-row"><span>{t("Support email")}</span><strong>{supportEmail}</strong></div>}
        {isOwner && (
          <div className="panel-footer">
            <span className="muted-text">{t("Service settings, AI and the server live in Admin Web.")}</span>
            <GlassButton className="button secondary" lens={false} onClick={() => void openAdminWeb()}>
              <ExternalLink size={15} /> {t("Open Admin Web")}
            </GlassButton>
          </div>
        )}
      </Panel>
      <Panel icon={<Sparkles size={20} />} title="AI in R9-CLOUD" subtitle="What the AI does for you, and how to tell.">
        <ul className="about-ai-list">
          <li>{t("Type a sentence such as \"warm afro house loops 122 bpm in A minor\" and press Enter: the AI turns it into filters you can remove.")}</li>
          <li>{t("Pack descriptions, tags and artists written by the AI carry a small AI mark.")}</li>
          <li>{t("The AI runs on the R9-CLOUD server. Your files and your account details are never sent to it.")}</li>
        </ul>
      </Panel>
    </div>
  );
}
