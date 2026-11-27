import { readCached } from "./remoteCache";
import { SourceImportProgress } from "./components/workspace/SourceImportProgress";
import { MediaDashboard } from "./components/workspace/MediaDashboard";
import { PackManagement } from "./components/workspace/PackManagement";
import { PackOrganizer } from "./components/workspace/PackOrganizer";
import { CoverSearch } from "./components/workspace/CoverSearch";
import { DriveBrowser } from "./components/workspace/DriveBrowser";
import {
  useCallback,
  useEffect,
  useId,
  useRef,
  useState,
  type ReactNode,
} from "react";
import {
  Sun,
  Moon,
  Laptop,
  Cloud,
  HardDrive,
  ShieldCheck,
  LockKeyhole,
  FolderOpen,
  RefreshCw,
  LoaderCircle,
  Server,
  KeyRound,
  LogOut,
  AudioLines,
  Plus,
  Users,
  History,
  FolderSync,
  CheckCircle2,
  FileArchive,
  Pause,
  Play,
  Trash2,
  Star,
  Download,
} from "lucide-react";
import { AdminCatalog, AdminCategories, AdminAutomation } from "./components/workspace/AdminCatalog";
import { ArchiveInspector } from "./components/workspace/ArchiveInspector";
import { SampleDrive } from "./components/workspace/SampleDrive";
import { Sheet } from "./components/workspace/Primitives";
import { motion } from "motion/react";
import { ArtistAdmin } from "./components/artists/ArtistAdmin";
import Particles from "./components/reactbits/Particles";
import { BlurText, CountUp, SpotlightCard, Squares, StarBorder } from "./components/reactbits";
import { LogoMark } from "./components/art";
import { useEffects, type EffectsChoice } from "./motion/EffectsProvider";
import { GlassButton } from "./components/glassyui/glass-button";
import { GlassSwitch } from "./components/glassyui/glass-switch";
import { t, applyPreferences } from "./i18n";
import { call, remote, bytes, errorMessage } from "./api";
import type { Settings, Session, Stats } from "./types";
type Notify = (message: string, error?: boolean) => void;
export function SignIn({ notify, onClose, onSuccess }: {
  notify: Notify; onClose: () => void; onSuccess: () => void;
}) {
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const pending = useRef(false), mounted = useRef(true);
  useEffect(() => { mounted.current = true; return () => {
    mounted.current = false;
    if (pending.current) void call("cancel_google_sign_in").catch(() => {});
  }; }, []);
  async function submit() {
    if (pending.current) return;
    pending.current = true; setBusy(true); setError("");
    try {
      await call("sign_in_google");
      if (mounted.current) {
        notify("Signed in. Welcome to your workspace."); onSuccess();
      }
    } catch (e) {
      if (mounted.current) { setError(t(errorMessage(e))); }
    } finally {
      pending.current = false;
      if (mounted.current) setBusy(false);
    }
  }
  return <Sheet open onOpenChange={(open) => { if (!open) onClose(); }}
    title="Your sounds. Your space." description="Sign in with Google to open your sound library."
    side="center" className="signin-sheet">
    <SignInParticles />
    <div className="signin-form">
      <div className="modal-symbol"><LogoMark size={30}/></div>
      {error && <div className="inline-error" role="alert">{error}</div>}
      <StarBorder className="signin-star">
      <button className="signin-google" type="button" disabled={!!busy}
        aria-busy={busy} onClick={() => void submit()}>
        {busy ? <LoaderCircle size={20} className="spin"/> : <GoogleMark/>}
        {t(busy ? "Waiting for Google…" : "Continue with Google")}
      </button>
      </StarBorder>
      <p className="signin-browser-note" role={busy ? "status" : undefined}>
        {t(busy ? "Complete sign-in in your browser. You will return to R9-CLOUD automatically." : "Your account opens securely in your browser.")}
      </p>
      {busy && <button className="button secondary full" type="button"
        onClick={() => void call("cancel_google_sign_in").catch((e) => setError(t(errorMessage(e))))}>{t("Cancel sign-in")}</button>}
      <p className="signin-role-note">{t("Your workspace access is assigned to your account.")}</p>
    </div>
  </Sheet>;
}
function SignInParticles() {
  const { level, visible } = useEffects();
  if (level === "off") return null;
  return <Particles particleCount={level === "full" ? 180 : 60} speed={0.06} paused={!visible || level !== "full"} />;
}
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
function TabUnderline({ active, id }: { active: boolean; id: string }) {
  const { level } = useEffects();
  if (!active || level === "off") return null;
  return <motion.span layoutId={id} className="tab-underline" transition={{ type: "spring", stiffness: 420, damping: 36 }} />;
}
function GoogleMark() {
  return <svg aria-hidden="true" width="20" height="20" viewBox="0 0 48 48">
    <path fill="#EA4335" d="M24 9.5c3.54 0 6.71 1.22 9.21 3.6l6.85-6.85C35.9 2.38 30.47 0 24 0 14.62 0 6.51 5.38 2.56 13.22l7.98 6.19C12.43 13.72 17.74 9.5 24 9.5Z"/>
    <path fill="#4285F4" d="M46.98 24.55c0-1.57-.15-3.09-.38-4.55H24v9.02h12.94c-.58 2.96-2.26 5.48-4.78 7.18l7.73 6C44.4 38.03 46.98 31.87 46.98 24.55Z"/>
    <path fill="#FBBC05" d="M10.53 28.59A14.41 14.41 0 0 1 9.75 24c0-1.59.27-3.13.76-4.59l-7.98-6.19A23.87 23.87 0 0 0 0 24c0 3.87.93 7.53 2.56 10.78l7.97-6.19Z"/>
    <path fill="#34A853" d="M24 48c6.48 0 11.93-2.13 15.91-5.8l-7.73-6c-2.15 1.45-4.92 2.3-8.18 2.3-6.26 0-11.57-4.22-13.47-9.91l-7.98 6.19C6.51 42.62 14.62 48 24 48Z"/>
  </svg>;
}
export function SettingsPage({
  notify,
  stats,
  session,
  onSignIn,
  refreshSession,
  refresh,
}: {
  notify: Notify;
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
      <div className="tab-bar">
        {[
          ["appearance", "Appearance"],
          ["storage", "Storage"],
          ["connections", "Connections"],
          ["account", "Account"],
        ].filter(([id]) => id !== "connections" || session.role === "owner").map(([id, label]) => (
          <button
            className={tab === id ? "active" : ""}
            key={id}
            onClick={() => setTab(id)}
          >
            {t(label)}
            <TabUnderline active={tab === id} id="settings-tab" />
          </button>
        ))}
      </div>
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
        </>
      )}
    </>
  );
}
interface Root {
  id: string;
  name: string;
  primary: boolean;
  enabled: boolean;
  autoZip: boolean;
  zipMode?: "off" | "index" | "extract-drive";
  initialized: boolean;
  lastScan: number;
  files: number;
  error?: string;
}
interface SourceData {
  configured: boolean;
  storage?: {
    policy: string;
    previewBytes: number;
    stagingBytes: number;
    previewLimitBytes: number;
    stagingLimitBytes: number;
    freeBytes: number;
  };
  roots: Root[];
  pollSeconds: number;
  jobs: {
    id: string;
    kind: string;
    state: string;
    attempts: number;
    error: string;
  }[];
  resources: { id: string; path: string; file: { name: string } }[];
}
interface Customer {
  id: string;
  email: string;
  status: string;
}
interface Audit {
  id: string;
  action: string;
  reason: string;
  actorId: string;
  createdAt: number;
}
export function OwnerPage({
  session,
  notify,
  onSignIn,
}: {
  session: Session;
  notify: Notify;
  onSignIn: () => void;
}) {
  const [tab, setTab] = useState("sources"),
    // Last known admin data first (instant), refreshed in the background.
    [data, setData] = useState<SourceData | null>(() => readCached<SourceData>("/v1/admin/sources")?.data ?? null),
    [customers, setCustomers] = useState<Customer[]>(() => readCached<{ users: Customer[] }>("/v1/admin/users")?.data.users ?? []),
    [audit, setAudit] = useState<Audit[]>(() => readCached<{ events: Audit[] }>("/v1/admin/audit")?.data.events ?? []),
    [folder, setFolder] = useState(""),
    [name, setName] = useState(""),
    [rights, setRights] = useState(false),
    [primary, setPrimary] = useState(false),
    [zipMode, setZipMode] = useState("index"),
    [browseOpen,setBrowseOpen]=useState(false),
    [inspectRoot, setInspectRoot] = useState<{ id: string; name: string } | null>(null),
    [busy, setBusy] = useState(false),
    [error, setError] = useState(""),
    [reason, setReason] = useState("");
  const load = useCallback(async () => {
    try {
      const d = await remote<SourceData>("GET", "/v1/admin/sources");
      setData(d);
      setError("");
    } catch (e) {
      setError(errorMessage(e));
    }
  }, []);
  useEffect(() => {
    if (session.role === "owner") {
      void load();
      const timer = setInterval(() => void load(), 15000);
      return () => clearInterval(timer);
    }
  }, [session.role, load]);
  useEffect(() => {
    if (session.role !== "owner") return;
    if (tab === "customers")
      void remote<{ users: Customer[] }>("GET", "/v1/admin/users")
        .then((d) => setCustomers(d.users))
        .catch((e) => setError(errorMessage(e)));
    if (tab === "audit")
      void remote<{ events: Audit[] }>("GET", "/v1/admin/audit")
        .then((d) => setAudit(d.events))
        .catch((e) => setError(errorMessage(e)));
  }, [tab, session.role]);
  async function action(id: string, action: string) {
    setBusy(true);
    try {
      await remote("PUT", `/v1/admin/sources/${id}`, { action });
      await load();
      notify("Folder settings updated.");
    } catch (e) {
      notify(errorMessage(e), true);
    } finally {
      setBusy(false);
    }
  }
  async function add() {
    setBusy(true);
    try {
      await remote("POST", "/v1/admin/sources", {
        folderUrl: folder,
        name,
        primary,
        zipMode,
        rightsAccepted: rights,
      });
      setFolder("");
      setName("");
      setRights(false);
      await load();
      notify("Folder connected. Auto Pack indexing has started.");
    } catch (e) {
      notify(errorMessage(e), true);
    } finally {
      setBusy(false);
    }
  }
  if (session.role !== "owner") return <>
    <Heading eyebrow="OWNER WORKSPACE" title="Owner console" subtitle="Your catalog. Your rules."/>
    <div className="locked-panel"><div className="modal-symbol"><LockKeyhole size={26}/></div>
      <h2>{t("Owner access only")}</h2><p>{t("Sign in with the Google account assigned as Owner.")}</p>
      {!session.authenticated && <GlassButton className="button primary" lens={false} onClick={onSignIn}>{t("Continue with Google")}</GlassButton>}
    </div>
  </>;
  return (
    <div className="owner-shell">
      <Heading
        eyebrow="OWNER WORKSPACE"
        title="Owner console"
        subtitle="Connect a folder. Let your library grow."
      />
      <nav className="owner-nav" aria-label="เมนูผู้ดูแล">
        {[
          ["overview", "ภาพรวม", ShieldCheck],
          ["sources", "Cloud sources", FolderSync],
          ["packs", "แพ็กเสียง", FileArchive],
          ["jobs", "สถานะ Remote ZIP", Download],
          ["covers", "ตั้งค่าปกและรวมแพ็ก", Star],
          ["sampledrive", "SampleDrive", Download],
          ["catalog", "Catalog", AudioLines],
          ["categories", "Categories", FolderOpen],
          ["artists", "Artists & collections", Star],
          ["customers", "Customers", Users],
          ["audit", "Activity log", History],
        ].map(([id, label, Icon]) => {
          const I = Icon as typeof Users;
          return (
            <button
              key={id as string}
              aria-current={tab === id ? "page" : undefined}
              className={tab === id ? "active" : ""}
              onClick={() => {setTab(id as string);document.getElementById("main-content")?.scrollTo({top:0});}}
            >
              <I size={15} />
              {t(label as string)}
              <TabUnderline active={tab === id} id="owner-tab" />
            </button>
          );
        })}
      </nav>
      <div className="owner-body">
      {error && (
        <div className="inline-error" role="alert">
          {error}
        </div>
      )}
      {tab === "overview" && <section className="owner-overview"><div className="owner-section-title"><ShieldCheck size={24}/><div><h2>ภาพรวมคลังของคุณ</h2><p>จัดการเสียง แหล่งที่มา และการนำเข้าในพื้นที่เดียว</p></div></div><div className="owner-metrics">{[["แหล่งเสียง",data?.roots.length??"—"],["เปิดติดตาม",data?.roots.filter(r=>r.enabled).length??"—"],["รอตรวจสอบ",data?.roots.filter(r=>r.error).length??"—"]].map(([label,value])=><SpotlightCard as="article" className="panel" key={label}><span>{label}</span><strong>{typeof value==="number"?<CountUp to={value}/>:value}</strong></SpotlightCard>)}</div><button className="button primary" onClick={()=>setTab("sources")}><FolderSync size={16}/>จัดการแหล่งเสียง</button></section>}
      {tab === "packs" && <PackManagement/>}
      {tab === "jobs" && <MediaDashboard/>}
      {tab === "covers" && <div className="settings-panel"><CoverSearch/><PackOrganizer/></div>}
      {tab === "catalog" && <AdminCatalog notify={notify} />}
      {tab === "sampledrive" && <SampleDrive notify={notify} />}
      {tab === "categories" && <AdminCategories notify={notify} />}
      {tab === "sources" && (
        <div className="settings-panel source-panel">
          <SourceImportProgress/>
          <AdminAutomation notify={notify} />
          <div className="info-card">
            <FolderSync size={22} />
            <div>
              <strong>
                {t("One main folder. As many extra sources as you need.")}
              </strong>
              <p>
                {t(
                  "First-level folders become packs. Nested folders become categories. Customers browse and use sounds; only the Owner manages sources.",
                )}
              </p>
            </div>
            <span
              className={`status-badge ${data?.configured ? "" : "offline"}`}
            >
              {t(data?.configured ? "CONNECTED" : "SETUP REQUIRED")}
            </span>
          </div>
          {data?.storage && (
            <section className="panel">
              <h2>{t("Cloud source storage")}</h2>
              <p className="muted-text">
                {t("Originals are received only when you use them.")}
              </p>
              <div className="detail-row">
                <span>{t("Preview cache")}</span>
                <strong>
                  {bytes(data.storage.previewBytes)} /{" "}
                  {bytes(data.storage.previewLimitBytes)}
                </strong>
              </div>
              <div className="detail-row">
                <span>{t("Temporary transfers")}</span>
                <strong>
                  {bytes(data.storage.stagingBytes)} /{" "}
                  {bytes(data.storage.stagingLimitBytes)}
                </strong>
              </div>
            </section>
          )}
          {data?.roots.map((root) => (
            <section className="panel source-card" key={root.id}>
              <div className="panel-heading">
                <div>
                  <div className="source-icon">
                    <FolderOpen size={23} />
                  </div>
                  <div>
                    <h2>
                      {root.name}{" "}
                      {root.primary && (
                        <span className="status-badge">{t("PRIMARY")}</span>
                      )}
                    </h2>
                    <p>
                      {root.files} {t("sounds")} ·{" "}
                      {t(
                        root.enabled
                          ? root.initialized
                            ? "Watching for changes"
                            : "Indexing…"
                          : "Paused",
                      )}
                    </p>
                  </div>
                </div>
                <span className="status-dot" />
              </div>
              <code className="muted-text">{root.id}</code><p className="muted-text">ตรวจไฟล์ใหม่ทุก 15 วินาที · ซิงก์ล่าสุด: {root.lastScan ? new Date(root.lastScan).toLocaleString("th-TH") : "ยังไม่เคยซิงก์"}</p>
              {root.error && <p className="inline-error">{root.error}</p>}
              <div className="source-actions">
                <GlassButton
                  className="button secondary"
                  lens={false}
                  disabled={busy}
                  onClick={() =>
                    void action(root.id, root.enabled ? "pause" : "resume")
                  }
                >
                  {root.enabled ? <Pause size={13} /> : <Play size={13} />}{" "}
                  {root.enabled ? "ปิดนำเข้าอัตโนมัติ" : "เปิดนำเข้าอัตโนมัติ"}
                </GlassButton>
                <GlassButton
                  className="button secondary"
                  lens={false}
                  disabled={busy}
                  onClick={() => void action(root.id, "rescan")}
                >
                  <RefreshCw size={13} />
                  {t("Rescan")}
                </GlassButton>
                {!root.primary && (
                  <button
                    className="text-button"
                    disabled={busy}
                    onClick={() => void action(root.id, "primary")}
                  >
                    <Star size={13} />
                    {t("Set as primary")}
                  </button>
                )}
                <label className="form-field zip-mode-field">{t("ZIP handling")}<select disabled={busy} value={root.zipMode ?? (root.autoZip ? "index" : "off")} onChange={e => {setBusy(true);void remote("PUT", `/v1/admin/sources/${root.id}`, {action:"zip-mode",zipMode:e.target.value}).then(load).catch(e=>notify(errorMessage(e),true)).finally(()=>setBusy(false));}}><option value="off">{t("Ignore archives")}</option><option value="index">Remote ZIP · {t("Index audio inside ZIP")}</option></select></label>
                <GlassButton className="button secondary ai-open-button" lens={false} disabled={busy} onClick={() => setInspectRoot({ id: root.id, name: root.name })}>
                  <FileArchive size={13} /> ดูสิ่งที่อยู่ใน ZIP
                </GlassButton>
                <details className="source-remove">
                  <summary>{t("Remove source")}</summary>
                  <p>
                    {t(
                      "Hide this source from the cloud catalog. Files already used in a DAW stay on customer devices.",
                    )}
                  </p>
                  <button
                    className="button danger"
                    disabled={busy}
                    onClick={() => void action(root.id, "remove")}
                  >
                    <Trash2 size={13} />
                    {t("Remove source")}
                  </button>
                </details>
              </div>
            </section>
          ))}
          <form
            className="panel source-add-form"
            onSubmit={(e) => {
              e.preventDefault();
              void add();
            }}
          >
            <div className="panel-heading">
              <div>
                <Plus size={20} />
                <div>
                  <h2>{t("Add Google Drive source")}</h2>
                  <p>
                    {t(
                      "Paste a folder link accessible to the server’s Google account.",
                    )}
                  </p>
                </div>
              </div>
            </div>
            <button type="button" className="button secondary drive-picker-trigger" onClick={()=>setBrowseOpen(true)}><FolderOpen size={18}/>เลือกโฟลเดอร์จาก Google Drive</button>
            <div className="form-grid">
              <label className="form-field">
                {t("Folder link or ID")}
                <input
                  value={folder}
                  onChange={(e) => setFolder(e.target.value)}
                  placeholder="https://drive.google.com/drive/folders/…"
                  required
                />
              </label>
              <label className="form-field">
                {t("Display name")}
                <input
                  value={name}
                  maxLength={120}
                  onChange={(e) => setName(e.target.value)}
                  placeholder="R9CLUB-STORE"
                />
              </label>
            </div>
            <Toggle
              label="Use as primary source"
              checked={primary}
              onChange={setPrimary}
            />
            <label className="form-field zip-mode-field">{t("ZIP handling")}<select value={zipMode} onChange={e => setZipMode(e.target.value)}><option value="off">{t("Ignore archives")}</option><option value="index">Remote ZIP · {t("Index audio inside ZIP")}</option></select></label>
            <label className="check-field">
              <input
                type="checkbox"
                checked={rights}
                onChange={(e) => setRights(e.target.checked)}
                required
              />
              {t(
                "I have permission to distribute these sounds to workspace customers.",
              )}
            </label>
            <div className="panel-footer">
              <span className="muted-text">
                {t(
                  "Checks for Drive changes every 30 seconds. New catalog entries are pushed to the app.",
                )}
              </span>
              <GlassButton
                type="submit"
                className="button primary"
                variant="prominent"
                lens={false}
                disabled={busy || !rights || !data?.configured}
              >
                {busy ? (
                  <LoaderCircle size={15} className="spin" />
                ) : (
                  <Plus size={15} />
                )}{" "}
                {t("Connect folder")}
              </GlassButton>
            </div>
            {data && !data.configured && (
              <p className="muted-text">
                {t(
                  "Configure GOOGLE_DRIVE_CLIENT_ID, GOOGLE_DRIVE_CLIENT_SECRET and GOOGLE_DRIVE_REFRESH_TOKEN on the backend first.",
                )}
              </p>
            )}
          </form>
          {!!data?.jobs.length && (
            <Panel
              icon={<RefreshCw size={19} />}
              title="Processing queue"
              subtitle="One audio job at a time to keep resource use steady."
            >
              {data.jobs.map((j) => (
                <div className="job-row" key={j.id}>
                  <strong>
                    {j.kind} · {t(j.state)}
                  </strong>
                  <span>{j.error || j.id.slice(0, 24)}</span>
                  <small>
                    {j.attempts} {t("retries")}
                  </small>
                </div>
              ))}
            </Panel>
          )}
          {!!data?.resources.length && (
            <Panel
              icon={<FolderOpen size={19} />}
              title="Other files"
              subtitle="Project files and documents stay in Drive. Only supported audio is published."
            >
              {data.resources.map((f) => (
                <div className="detail-row" key={f.id}>
                  <span>{f.path}</span>
                  <strong>{f.file.name}</strong>
                </div>
              ))}
            </Panel>
          )}
        </div>
      )}
      {tab === "customers" && (
        <>
          <label className="form-field approval-reason">
            {t("Reason for account change")}
            <input
              value={reason}
              onChange={(e) => setReason(e.target.value)}
              placeholder={t("Required for the activity log")}
            />
          </label>
          <div className="data-table">
            <table>
              <thead>
                <tr>
                  {["Email", "Access", "Action"].map((v) => (
                    <th key={v}>{t(v)}</th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {customers.map((c) => (
                  <tr key={c.id}>
                    <td data-label={t("Email")}>{c.email}</td>
                    <td data-label={t("Access")}>
                      <span className="status-badge">{t(c.status)}</span>
                    </td>
                    <td data-label={t("Action")}>
                      {c.id !== session.userId && (
                        <GlassButton
                          className="button secondary"
                          lens={false}
                          disabled={
                            busy ||
                            new TextEncoder().encode(reason.trim()).length < 8
                          }
                          onClick={() => {
                            setBusy(true);
                            void remote(
                              "PUT",
                              `/v1/admin/users/${c.id}/status`,
                              {
                                status:
                                  c.status === "active"
                                    ? "suspended"
                                    : "active",
                                reason,
                              },
                            )
                              .then(() => {
                                setCustomers((v) =>
                                  v.map((u) =>
                                    u.id === c.id
                                      ? {
                                          ...u,
                                          status:
                                            c.status === "active"
                                              ? "suspended"
                                              : "active",
                                        }
                                      : u,
                                  ),
                                );
                                notify("Account access updated.");
                              })
                              .catch((e) => notify(errorMessage(e), true))
                              .finally(() => setBusy(false));
                          }}
                        >
                          {t(c.status === "active" ? "Suspend" : "Approve")}
                        </GlassButton>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </>
      )}
      {tab === "artists" && <ArtistAdmin notify={notify} />}
      {tab === "audit" && (
        <div className="data-table">
          <table>
            <thead>
              <tr>
                {["Action", "Reason", "Actor", "Time"].map((v) => (
                  <th key={v}>{t(v)}</th>
                ))}
              </tr>
            </thead>
            <tbody>
              {audit.map((e) => (
                <tr key={e.id}>
                  <td data-label={t("Action")}>{e.action}</td>
                  <td data-label={t("Reason")}>{e.reason}</td>
                  <td data-label={t("Actor")} title={e.actorId}>
                    {e.actorId.slice(0, 8)}
                  </td>
                  <td data-label={t("Time")}>
                    {new Date(e.createdAt).toLocaleString()}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
<Sheet open={browseOpen} onOpenChange={setBrowseOpen} side="center" title="เลือกโฟลเดอร์ Google Drive" className="drive-picker-sheet"><DriveBrowser roots={data?.roots} onChoose={(id,name)=>{setFolder(id);setName(name);setBrowseOpen(false);}}/></Sheet>
      <ArchiveInspector root={inspectRoot} onClose={() => setInspectRoot(null)} notify={notify} />
      </div>
    </div>
  );
}
function Heading({
  eyebrow,
  title,
  subtitle,
}: {
  eyebrow: string;
  title: string;
  subtitle: string;
}) {
  void eyebrow;
  return (
    <div className="page-heading page-banner">
      <Squares squareSize={34} speed={0.2} />
      <div>
        <BlurText text={t(title)} />
        <p>{t(subtitle)}</p>
      </div>
    </div>
  );
}
function Panel({
  icon,
  title,
  subtitle,
  children,
}: {
  icon: ReactNode;
  title: string;
  subtitle: string;
  children: ReactNode;
}) {
  return (
    <SpotlightCard as="section" className="panel">
      <div className="panel-heading">
        <div>
          {icon}
          <div>
            <h2>{t(title)}</h2>
            <p>{t(subtitle)}</p>
          </div>
        </div>
      </div>
      {children}
    </SpotlightCard>
  );
}
function Toggle({
  label,
  checked,
  onChange,
  disabled = false,
}: {
  label: string;
  checked: boolean;
  onChange: (v: boolean) => void;
  disabled?: boolean;
}) {
  return (
    <label className="preference-toggle">
      <span>{t(label)}</span>
      <GlassSwitch
        checked={checked}
        onCheckedChange={onChange}
        disabled={disabled}
        aria-label={t(label)}
      />
    </label>
  );
}
