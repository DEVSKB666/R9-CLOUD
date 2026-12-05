import { Alert } from "./Alert";
import { useCallback, useEffect, useRef, useState } from "react";
import {
  AudioLines,
  Check,
  ChevronLeft,
  ChevronRight,
  Cloud,
  FolderSync,
  ImagePlus,
  LoaderCircle,
  Plus,
  RefreshCw,
  RotateCcw,
  Search,
  SlidersHorizontal,
} from "lucide-react";
import { call, errorMessage, isUiPreview, remote } from "../../lib/api";
import { t } from "../../lib/i18n";
import { PackArt } from "../../components/ui/Waveform";
import { Sheet } from "../../components/ui/Primitives";
type Notify = (message: string, error?: boolean) => void;
interface Category {
  id: string;
  parentId: string | null;
  name: string;
}
interface ClassificationDecision {
  value: string | null;
  status: string;
  evidence: string[];
}
interface Asset {
  classification?: {
    genre: ClassificationDecision;
    instrument: ClassificationDecision;
    needsReview: boolean;
  };
  archiveProvenance?: {
    entryPath: string;
    packFolder?: { folder: string; name: string; needsReview: boolean } | null;
  };
  id: string;
  assetKind: "sample" | "preset";
  name: string;
  filename: string;
  pack: string;
  packId: string;
  genre: string;
  instrument: string;
  kind: string;
  tags: string[];
  categoryIds: string[];
  coverAssetId?: string | null;
  overriddenFields: string[];
  bpm: number | null;
  key: string | null;
}
interface Candidate {
  id: string;
  source: string;
  filename: string;
  coverAssetId: string | null;
  status: string;
}
export function AdminCatalog({ notify }: { notify: Notify }) {
  const [assets, setAssets] = useState<Asset[]>([]),
    [total, setTotal] = useState(0),
    [offset, setOffset] = useState(0),
    [query, setQuery] = useState(""),
    [kind, setKind] = useState(""),
    [selected, setSelected] = useState<string[]>([]),
    [editing, setEditing] = useState<Asset | null>(null),
    [bulk, setBulk] = useState(false),
    [categories, setCategories] = useState<Category[]>([]),
    [loading, setLoading] = useState(true),
    [error, setError] = useState("");
  const [review, setReview] = useState(false);
  const revision = useRef(0);
  const load = useCallback(async () => {
    const r = ++revision.current;
    setLoading(true);
    try {
      const qs = new URLSearchParams({
        text: query,
        kind,
        review: String(review),
        offset: String(offset),
        limit: "100",
      });
      const [result, cats] = await Promise.all([
        remote<{ assets: Asset[]; total: number }>(
          "GET",
          `/v1/admin/assets?${qs}`,
        ),
        remote<{ categories: Category[] }>("GET", "/v1/admin/categories"),
      ]);
      if (r !== revision.current) return;
      setAssets(result.assets);
      setTotal(result.total);
      setCategories(cats.categories);
      setError("");
    } catch (e) {
      if (r === revision.current) setError(errorMessage(e));
    } finally {
      if (r === revision.current) setLoading(false);
    }
  }, [query, kind, offset, review]);
  useEffect(() => {
    const timer = setTimeout(() => void load(), 180);
    return () => {
      clearTimeout(timer);
      revision.current++;
    };
  }, [load]);
  useEffect(() => {
    setOffset(0);
    setSelected([]);
  }, [query, kind, review]);
  const all = assets.length > 0 && assets.every((a) => selected.includes(a.id));
  return (
    <section className="admin-catalog" aria-label={t("Catalog management")}><div className="owner-section-title"><AudioLines size={24}/><div><h2>เสียงและพรีเซ็ต</h2><p>ค้นหา ตรวจสอบ และแก้ไขข้อมูลในคลัง</p></div></div>
      <div className="panel admin-toolbar">
        <label className="admin-search">
          <Search size={17} />
          <input
            aria-label={t("Search catalog")}
            placeholder={t("Search names and tags")}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
        </label>
        <select
          aria-label={t("Asset type")}
          value={kind}
          onChange={(e) => setKind(e.target.value)}
        >
          <option value="">{t("All assets")}</option>
          <option value="sample">{t("Samples")}</option>
          <option value="preset">{t("Presets")}</option>
        </select>
        <button
          className={`button secondary ${review ? "active" : ""}`}
          aria-pressed={review}
          onClick={() => setReview((v) => !v)}
        >
          {t("Needs review")}
        </button>
        <button
          className="button secondary"
          disabled={!selected.length}
          onClick={() => setBulk(true)}
        >
          <SlidersHorizontal size={15} />
          {t("Edit selected")} ({selected.length})
        </button>
        <button
          className="icon-button"
          aria-label={t("Refresh catalog")}
          onClick={() => void load()}
        >
          <RefreshCw size={17} className={loading ? "spin" : ""} />
        </button>
      </div>
      {error && (
        <div className="inline-error" role="alert">
          {error}
        </div>
      )}
      {assets.length ? (
        <div className="panel admin-assets" aria-busy={loading}>
          <label className="check-field">
            <input
              type="checkbox"
              checked={all}
              onChange={() => setSelected(all ? [] : assets.map((a) => a.id))}
            />
            {t("Select page")} · {total.toLocaleString()} {t("items")}
          </label>
          {assets.map((asset) => (
            <article className="admin-asset-row" key={asset.id}>
              <input
                aria-label={`${t("Select")}: ${asset.name}`}
                type="checkbox"
                checked={selected.includes(asset.id)}
                onChange={(e) =>
                  setSelected((prev) =>
                    e.target.checked
                      ? [...prev, asset.id]
                      : prev.filter((id) => id !== asset.id),
                  )
                }
              />
              <PackArt
                small
                color={asset.assetKind === "preset" ? "amber" : "mint"}
                coverAssetId={asset.coverAssetId}
              />
              <button
                className="admin-asset-name"
                onClick={() => setEditing(asset)}
              >
                <strong>{asset.name}</strong>
                <span>
                  {asset.pack} · {asset.filename}
                </span>
                {(asset.classification?.needsReview ||
                  asset.archiveProvenance?.packFolder?.needsReview) && (
                  <small className="review-label">{t("Needs review")}</small>
                )}
              </button>
              <span className="status-badge">
                {t(
                  asset.assetKind === "preset"
                    ? "Preset"
                    : asset.instrument || "Sample",
                )}
              </span>
              <button
                className="button secondary"
                onClick={() => setEditing(asset)}
              >
                {t("Edit")}
              </button>
            </article>
          ))}
          <div className="admin-pagination">
            <span>
              {offset + 1}–{Math.min(offset + assets.length, total)} /{" "}
              {total.toLocaleString()}
            </span>
            <button
              className="icon-button"
              disabled={!offset || loading}
              aria-label={t("Previous")}
              onClick={() => setOffset(Math.max(0, offset - 100))}
            >
              <ChevronLeft size={18} />
            </button>
            <button
              className="icon-button"
              disabled={offset + 100 >= total || loading}
              aria-label={t("Next")}
              onClick={() => setOffset(offset + 100)}
            >
              <ChevronRight size={18} />
            </button>
          </div>
        </div>
      ) : (
        <div className="empty-state">
          <Cloud size={28} />
          <h2>{t(loading ? "Loading catalog" : "No assets found")}</h2>
          <p>{t("Connect a Drive folder to begin automatic indexing.")}</p>
        </div>
      )}
      <Sheet
        open={!!editing || bulk}
        onOpenChange={(open) => {
          if (!open) {
            setEditing(null);
            setBulk(false);
          }
        }}
        title={bulk ? "Edit selected assets" : "Edit asset"}
        className="metadata-sheet"
      >
        {(editing || bulk) && (
          <MetadataEditor
            key={editing?.id ?? "bulk"}
            asset={editing}
            ids={bulk ? selected : [editing!.id]}
            categories={categories}
            notify={notify}
            saved={() => {
              setEditing(null);
              setBulk(false);
              void load();
            }}
          />
        )}
      </Sheet>
    </section>
  );
}
function MetadataEditor({
  asset,
  ids,
  categories,
  notify,
  saved,
}: {
  asset: Asset | null;
  ids: string[];
  categories: Category[];
  notify: Notify;
  saved: () => void;
}) {
  const [name, setName] = useState(asset?.name ?? ""),
    [genre, setGenre] = useState(asset?.genre ?? ""),
    [instrument, setInstrument] = useState(asset?.instrument ?? ""),
    [tags, setTags] = useState(asset?.tags.join(", ") ?? ""),
    [categoryIds, setCategoryIds] = useState(asset?.categoryIds ?? []),
    [dirty, setDirty] = useState<string[]>([]),
    [resets, setResets] = useState<string[]>([]),
    [busy, setBusy] = useState(false),
    [cover, setCover] = useState(asset?.coverAssetId),
    [candidates, setCandidates] = useState<Candidate[]>([]),
    [scope, setScope] = useState("asset");
  useEffect(() => {
    if (!asset) return;
    void remote<{ candidates: Candidate[] }>(
      "GET",
      `/v1/admin/assets/${asset.id}/cover-candidates`,
    )
      .then((d) => setCandidates(d.candidates))
      .catch((e) => notify(errorMessage(e), true));
  }, [asset, notify]);
  function mark(field: string) {
    setDirty((p) => (p.includes(field) ? p : [...p, field]));
    setResets((p) => p.filter((x) => x !== field));
  }
  async function save(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    try {
      const values: Record<string, unknown> = {
        name: name.trim(),
        genre: genre.trim(),
        instrument: instrument.trim(),
        tags: tags
          .split(",")
          .map((x) => x.trim())
          .filter(Boolean),
        categoryIds,
      };
      const patch = Object.fromEntries(
        dirty
          .filter((field) => !resets.includes(field))
          .map((field) => [field, values[field]]),
      );
      if (ids.length === 1)
        await remote("PATCH", `/v1/admin/assets/${ids[0]}/metadata`, {
          patch,
          resetFields: resets,
          reason: "Owner edited asset metadata",
        });
      else
        await remote("PATCH", "/v1/admin/assets/metadata", {
          ids,
          patch,
          resetFields: resets,
          reason: "Owner edited selected assets",
        });
      notify("Catalog updated. Manual changes survive Drive sync.");
      saved();
    } catch (e) {
      notify(errorMessage(e), true);
    } finally {
      setBusy(false);
    }
  }
  async function chooseCover(coverAssetId: string | null) {
    if (!asset) return;
    setBusy(true);
    try {
      await remote(
        "PUT",
        `/v1/admin/${scope === "pack" ? "packs" : "assets"}/${scope === "pack" ? asset.packId : asset.id}/cover`,
        { coverAssetId },
      );
      setCover(coverAssetId);
      notify("Cover updated.");
    } catch (e) {
      notify(errorMessage(e), true);
    } finally {
      setBusy(false);
    }
  }
  async function upload(file: File | undefined) {
    if (!file) return;
    if (
      !/^image\/(jpeg|png|webp)$/.test(file.type) ||
      file.size > 10 * 1024 * 1024
    ) {
      notify("Choose JPEG, PNG or WebP up to 10 MB.", true);
      return;
    }
    setBusy(true);
    try {
      const data = await new Promise<string>((resolve, reject) => {
        const reader = new FileReader();
        reader.onload = () => resolve(String(reader.result).split(",")[1]);
        reader.onerror = reject;
        reader.readAsDataURL(file);
      });
      const result = await remote<{ coverAssetId: string }>(
        "POST",
        "/v1/admin/covers",
        { data },
      );
      await chooseCover(result.coverAssetId);
    } catch (e) {
      notify(errorMessage(e), true);
    } finally {
      setBusy(false);
    }
  }
  return (
    <div className="metadata-editor">
      {asset?.classification && (
        <section className="metadata-evidence">
          <h3>{t("Classification evidence")}</h3>
          <p>
            {t(
              "Labels come from explicit file and folder names. Conflicting or missing evidence stays unclassified.",
            )}
          </p>
          {(["genre", "instrument"] as const).map((field) => {
            const decision = asset.classification![field];
            return (
              <div key={field}>
                <strong>
                  {t(field === "genre" ? "Genre" : "Instrument")}:{" "}
                  {decision.value ? t(decision.value) : t("Unclassified")}
                </strong>
                <span className="status-badge">
                  {t(
                    decision.status === "manual"
                      ? "Manual"
                      : decision.status === "metadata"
                        ? "From names and folders"
                        : decision.status === "conflicting"
                          ? "Needs review"
                          : "Unclassified",
                  )}
                </span>
                {decision.evidence.length > 0 && (
                  <small>{decision.evidence.join(" · ")}</small>
                )}
              </div>
            );
          })}
        </section>
      )}
      {asset?.archiveProvenance && (
        <section className="metadata-evidence">
          <h3>{t("Original archive location")}</h3>
          <code>{asset.archiveProvenance.entryPath}</code>
          {asset.archiveProvenance.packFolder?.folder && (
            <p>
              {t("Pack folder")}: {asset.archiveProvenance.packFolder.folder}
            </p>
          )}
          {asset.archiveProvenance.packFolder?.needsReview && (
            <p className="review-label">
              {t(
                "Folder boundaries need review. Producer attribution is not assigned automatically.",
              )}
            </p>
          )}
        </section>
      )}
      {asset && (
        <section className="cover-editor">
          <PackArt color="mint" name={asset.pack} coverAssetId={cover} />
          <div>
            <h3>{t("Artwork")}</h3>
            <label className="form-field">
              {t("Apply cover to")}
              <select value={scope} onChange={(e) => setScope(e.target.value)}>
                <option value="asset">{t("This asset")}</option>
                <option value="pack">{t("Entire pack")}</option>
              </select>
            </label>
            <label
              className={`button secondary upload-cover ${busy || isUiPreview ? "disabled" : ""}`}
            >
              <ImagePlus size={16} />
              {t("Upload cover")}
              <input
                aria-label={t("Upload cover")}
                type="file"
                accept="image/jpeg,image/png,image/webp"
                disabled={busy || isUiPreview}
                onChange={(e) => {
                  void upload(e.target.files?.[0]);
                  e.target.value = "";
                }}
              />
            </label>
            <button
              className="text-button"
              disabled={busy || isUiPreview}
              onClick={() => void chooseCover(null)}
            >
              <RotateCcw size={14} />
              {t("Use automatic cover")}
            </button>
          </div>
          {candidates.length > 0 && (
            <div className="cover-candidates">
              {candidates.map((c) => (
                <button
                  key={c.id}
                  className="cover-candidate"
                  disabled={busy || !c.coverAssetId || isUiPreview}
                  onClick={() => void chooseCover(c.coverAssetId)}
                >
                  <PackArt small color="mint" coverAssetId={c.coverAssetId} />
                  <span>
                    {c.filename}
                    <small>{t(c.status)}</small>
                  </span>
                </button>
              ))}
            </div>
          )}
        </section>
      )}
      <form onSubmit={(e) => void save(e)}>
        <p className="muted-text">
          {t(
            asset
              ? "Manual changes survive every Drive sync. Reset a field to restore automatic metadata."
              : "Only fields you change will be applied to every selected asset.",
          )}
        </p>
        {[
          ["name", "Name", name, setName],
          ["genre", "Genre", genre, setGenre],
          ["instrument", "Instrument", instrument, setInstrument],
          ["tags", "Tags separated by commas", tags, setTags],
        ]
          .filter(([field]) => !!asset || field !== "name")
          .map(([field, label, value, setter]) => (
            <div className="metadata-field" key={field as string}>
              <label className="form-field">
                {t(label as string)}
                <input
                  value={value as string}
                  maxLength={field === "tags" ? 4096 : 160}
                  disabled={busy || resets.includes(field as string)}
                  onChange={(e) => {
                    (setter as (v: string) => void)(e.target.value);
                    mark(field as string);
                  }}
                />
              </label>
              <button
                className={`icon-button ${resets.includes(field as string) ? "active" : ""}`}
                type="button"
                aria-label={`${t("Reset automatic")}: ${t(label as string)}`}
                aria-pressed={resets.includes(field as string)}
                onClick={() =>
                  setResets((p) =>
                    p.includes(field as string)
                      ? p.filter((x) => x !== field)
                      : [...p, field as string],
                  )
                }
              >
                <RotateCcw size={15} />
              </button>
              {asset?.overriddenFields?.includes(field as string) && (
                <span className="status-badge">{t("Manual")}</span>
              )}
            </div>
          ))}
        <fieldset className="category-choices">
          <legend>{t("Categories")}</legend>
          {categories.length ? (
            categories.map((c) => (
              <label className="check-field" key={c.id}>
                <input
                  type="checkbox"
                  checked={categoryIds.includes(c.id)}
                  onChange={(e) => {
                    setCategoryIds((p) =>
                      e.target.checked
                        ? [...p, c.id]
                        : p.filter((x) => x !== c.id),
                    );
                    mark("categoryIds");
                  }}
                />
                {c.parentId &&
                  `${categories.find((p) => p.id === c.parentId)?.name ?? ""} / `}
                {c.name}
              </label>
            ))
          ) : (
            <p className="muted-text">
              {t("Create categories in the Categories tab.")}
            </p>
          )}
        </fieldset>
        <button
          className="text-button"
          type="button"
          onClick={() =>
            setResets((p) =>
              p.includes("categoryIds")
                ? p.filter((x) => x !== "categoryIds")
                : [...p, "categoryIds"],
            )
          }
        >
          <RotateCcw size={14} />
          {t(
            resets.includes("categoryIds")
              ? "Cancel category reset"
              : "Reset categories",
          )}
        </button>
        <div className="editor-save">
          <button
            className="button primary"
            disabled={busy || (!dirty.length && !resets.length) || isUiPreview}
          >
            {busy ? (
              <LoaderCircle size={16} className="spin" />
            ) : (
              <Check size={16} />
            )}{" "}
            {t("Save changes")}
          </button>
          <span className="muted-text">
            {ids.length} {t("items")}
          </span>
        </div>
      </form>
    </div>
  );
}
export function AdminCategories({ notify }: { notify: Notify }) {
  const [categories, setCategories] = useState<Category[]>([]),
    [name, setName] = useState(""),
    [parentId, setParentId] = useState(""),
    [busy, setBusy] = useState(false),
    [error, setError] = useState("");
  const load = useCallback(
    () =>
      remote<{ categories: Category[] }>("GET", "/v1/admin/categories")
        .then((d) => setCategories(d.categories))
        .catch((e) => setError(errorMessage(e))),
    [],
  );
  useEffect(() => {
    void load();
  }, [load]);
  async function add(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    try {
      await remote("POST", "/v1/admin/categories", {
        name: name.trim(),
        parentId: parentId || null,
      });
      setName("");
      await load();
      notify("Category created.");
    } catch (e) {
      notify(errorMessage(e), true);
    } finally {
      setBusy(false);
    }
  }
  return (
    <div className="settings-panel">
      <form className="panel" onSubmit={(e) => void add(e)}>
        <h2>{t("Categories")}</h2>
        <p className="muted-text">
          {t("Organize samples and presets with your own categories.")}
        </p>
        {error && (
          <div className="inline-error" role="alert">
            {error}
          </div>
        )}
        <div className="form-grid">
          <label className="form-field">
            {t("Category name")}
            <input
              value={name}
              onChange={(e) => setName(e.target.value)}
              maxLength={80}
              required
            />
          </label>
          <label className="form-field">
            {t("Parent category")}
            <select
              value={parentId}
              onChange={(e) => setParentId(e.target.value)}
            >
              <option value="">{t("Top level")}</option>
              {categories.map((c) => (
                <option value={c.id} key={c.id}>
                  {c.name}
                </option>
              ))}
            </select>
          </label>
        </div>
        <button className="button primary" disabled={busy || isUiPreview}>
          <Plus size={16} />
          {t("Add category")}
        </button>
      </form>
      <div className="panel category-tree">
        {categories.map((c) => (
          <div className="detail-row" key={c.id}>
            <span>
              {c.parentId
                ? `${categories.find((p) => p.id === c.parentId)?.name ?? ""} / `
                : ""}
              {c.name}
            </span>
          </div>
        ))}
      </div>
    </div>
  );
}
interface Connection {
  configured: boolean;
  connected: boolean;
  reauthorizationRequired?: boolean;
  source: string;
  clientId?: string;
  clientSource?: string;
  redirectUri?: string;
}
/** Paste a Google OAuth client (Web application) for Drive. The secret goes
 * to the server sealed and is never shown again. */
function DriveClientForm({connection,notify,saved}:{connection:Connection|null;notify:Notify;saved:()=>void}) {
 const [open,setOpen]=useState(false),[id,setId]=useState(""),[secret,setSecret]=useState(""),[busy,setBusy]=useState(false);
 const redirect=connection?.redirectUri??"";
 if(!open) return <p className="drive-client-line">OAuth client: <code>{connection?.clientId||"—"}</code> <button className="text-button" onClick={()=>setOpen(true)}>เปลี่ยน client</button></p>;
 return <form className="drive-client-form" onSubmit={async(e)=>{e.preventDefault();setBusy(true);try{await remote("PUT","/v1/admin/drive/client",{clientId:id.trim(),clientSecret:secret.trim()});setSecret("");setOpen(false);notify("บันทึก client แล้ว กดเชื่อมต่อ Google Drive อีกครั้ง");saved();}catch(err){notify(errorMessage(err),true);}finally{setBusy(false);}}}>
  <p>สร้าง OAuth client แบบ <strong>Web application</strong> ใน Google Cloud และใส่ Authorized redirect URI นี้: <code>{redirect}</code> {redirect&&<button type="button" className="text-button" onClick={()=>{void navigator.clipboard.writeText(redirect);notify("คัดลอกแล้ว");}}>คัดลอก</button>}</p>
  <label>Client ID<input value={id} onChange={(e)=>setId(e.target.value)} placeholder="….apps.googleusercontent.com" autoComplete="off" spellCheck={false} required/></label>
  <label>Client secret<input type="password" value={secret} onChange={(e)=>setSecret(e.target.value)} autoComplete="off" required/></label>
  <div className="source-actions"><button className="button" disabled={busy||!id.trim()||!secret.trim()}>บันทึก</button><button type="button" className="text-button" onClick={()=>{setOpen(false);setSecret("");}}>ยกเลิก</button></div>
 </form>;
}
export function AdminAutomation({notify}:{notify:Notify}) {
 const [connection,setConnection]=useState<Connection|null>(null),[error,setError]=useState(""),[busy,setBusy]=useState(false),[redirect,setRedirect]=useState("");
 const load=useCallback(async()=>{try{setConnection(await remote<Connection>("GET","/v1/admin/drive/connection"));setError("");}catch(e){setError(errorMessage(e));}},[]);
 useEffect(()=>{void load();const t=setInterval(()=>void load(),10000);return()=>clearInterval(t);},[load]);
 return <section className="panel connection-card"><div className="panel-heading"><div><FolderSync size={24}/><div><h2>Google Drive · Remote ZIP</h2><p>{connection?.reauthorizationRequired ? "สิทธิ์ Google Drive หมดอายุ กดเชื่อมต่อเพื่อให้ระบบสแกนและเล่นเสียงต่อ" : connection?.connected ? "เชื่อมต่อแล้ว · อ่านเสียงโดยไม่แตก ZIP กลับ Drive" : "เชื่อมบัญชีที่เข้าถึงแหล่งเสียง"}</p></div></div></div>{error&&<Alert title="เชื่อมต่อ Drive ไม่สำเร็จ" tone="error">{error}</Alert>}<div className="source-actions"><button className="button secondary" disabled={busy||isUiPreview||!connection?.configured} onClick={async()=>{setBusy(true);try{const r=await call<{redirectUri?:string}>("open_google_auth");setRedirect(r?.redirectUri??"");notify("Continue Google authorization in your browser, then return here.");}catch(e){notify(errorMessage(e),true);}finally{setBusy(false);}}}>เชื่อมต่อ Google Drive</button>{redirect&&<p className="redirect-hint">ถ้า Google ขึ้น <code>redirect_uri_mismatch</code> ให้เพิ่มที่อยู่นี้ใน Google Cloud Console → Credentials → OAuth client → Authorized redirect URIs: <code>{redirect}</code> <button className="text-button" onClick={()=>{void navigator.clipboard.writeText(redirect);notify("คัดลอกแล้ว");}}>คัดลอก</button></p>}{connection?.connected&&<button className="text-button" disabled={busy||isUiPreview} onClick={async()=>{setBusy(true);try{await remote("POST","/v1/admin/drive/disconnect",{});await load();notify("ตัดการเชื่อมต่อแล้ว");}catch(e){notify(errorMessage(e),true);}finally{setBusy(false);}}}>ตัดการเชื่อมต่อ</button>}</div><DriveClientForm connection={connection} notify={notify} saved={()=>void load()}/></section>;
}
