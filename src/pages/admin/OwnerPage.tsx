import { readCached } from "../../lib/remoteCache";
import { SourceImportProgress } from "./SourceImportProgress";
import { MediaDashboard } from "./MediaDashboard";
import { PackManagement } from "./PackManagement";
import { PackOrganizer } from "./PackOrganizer";
import { CoverSearch } from "./CoverSearch";
import { DriveBrowser } from "./DriveBrowser";
import { useCallback, useEffect, useState } from "react";
import { ShieldCheck, LockKeyhole, FolderOpen, RefreshCw, LoaderCircle, AudioLines, Plus, Users, History, FolderSync, FileArchive, Pause, Play, Trash2, Star, Download } from "lucide-react";
import { AdminCatalog, AdminCategories, AdminAutomation } from "./AdminCatalog";
import { ArchiveInspector } from "./ArchiveInspector";
import { SampleDrive } from "./SampleDrive";
import { Sheet } from "../../components/ui/Primitives";
import { ArtistAdmin } from "./ArtistAdmin";
import { CountUp, SpotlightCard } from "../../components/reactbits";
import { GlassButton } from "../../components/glassyui/glass-button";
import { t } from "../../lib/i18n";
import { remote, bytes, errorMessage } from "../../lib/api";
import type { Session } from "../../lib/types";
import { Heading, Panel, TabUnderline, Toggle } from "../../components/ui/PageSections";

type Notify = (message: string, error?: boolean) => void;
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
