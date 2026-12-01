import { useCallback, useEffect, useRef, useState } from "react";
import { ChevronLeft, ChevronRight, Download, FolderSync, LoaderCircle, RefreshCw, Search, Upload } from "lucide-react";
import { bytes, errorMessage, isUiPreview, remote } from "../../lib/api";
import { t } from "../../lib/i18n";
import { Sheet } from "../../components/ui/Primitives";

interface Pack { id: number; title: string; url: string; size: string; download: string; direct: string; resolved?: string; category: string }
interface Job { id: string; postId: number; rootId: string; title: string; state: string; phase: string; error: string; downloadedBytes: number; totalBytes: number; uploadedBytes: number; completedFiles: number; totalFiles: number }
interface Data { packs: Pack[]; total: number; jobs: Job[]; roots: { id: string; name: string; primary: boolean }[]; connected: boolean }
type Target = { postId: number; title: string; direct: string; job?: Job };

function exportPage(packs: Pack[], format: "json" | "csv") {
  const fields = ["id", "title", "category", "size", "download", "direct", "url"] as const;
  const cell = (value: unknown) => { const s = String(value ?? ""); return `"${(/^[=+@\-\t\r]/.test(s) ? "'" + s : s).replaceAll('"', '""')}"`; };
  const rows = packs.map(p => ({ ...p, direct: p.direct || p.resolved || "" }));
  const body = format === "json" ? JSON.stringify(rows, null, 2) : "\uFEFF" + [fields.join(","), ...rows.map(p => fields.map(f => cell(p[f])).join(","))].join("\r\n");
  const url = URL.createObjectURL(new Blob([body], { type: format === "json" ? "application/json" : "text/csv;charset=utf-8" }));
  const link = document.createElement("a"); link.href = url; link.download = `sampledrive_packs_page.${format}`; link.click(); setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export function SampleDrive({ notify }: { notify: (message: string, error?: boolean) => void }) {
  const [data, setData] = useState<Data | null>(null), [query, setQuery] = useState(""), [offset, setOffset] = useState(0);
  const [loading, setLoading] = useState(true), [busy, setBusy] = useState(false), [error, setError] = useState("");
  const [nextPage, setNextPage] = useState(1), [hasMore, setHasMore] = useState(true), [status, setStatus] = useState("");
  const [target, setTarget] = useState<Target | null>(null), [rootId, setRootId] = useState(""), [direct, setDirect] = useState("");
  const revision = useRef(0), mutation = useRef(false);
  const load = useCallback(async (showLoading = false) => {
    const rev = ++revision.current;
    if (showLoading) setLoading(true);
    try {
      const result = await remote<Data>("GET", `/v1/admin/sampledrive?${new URLSearchParams({ text: query, offset: String(offset) })}`);
      if (rev === revision.current) { setData(result); setError(""); }
    } catch (e) { if (rev === revision.current) setError(errorMessage(e)); }
    finally { if (rev === revision.current) setLoading(false); }
  }, [query, offset]);
  useEffect(() => {
    const timer = setTimeout(() => void load(true), 180), poll = setInterval(() => void load(), 4000);
    return () => { clearTimeout(timer); clearInterval(poll); revision.current++; };
  }, [load]);
  async function mutate(action: () => Promise<void>) {
    if (mutation.current) return;
    mutation.current = true; setBusy(true); setError("");
    try { await action(); await load(); } catch (e) { setError(errorMessage(e)); }
    finally { mutation.current = false; setBusy(false); }
  }
  async function sync(page: number) {
    await mutate(async () => {
      const result = await remote<{ count: number; nextPage: number; hasMore: boolean }>("POST", "/v1/admin/sampledrive/sync", { page });
      setNextPage(result.nextPage); setHasMore(result.hasMore); setOffset(0);
      setStatus(`${t("Packs fetched")}: ${result.count} · ${t("Page")} ${page}`);
    });
  }
  async function importJson(file: File | undefined) {
    if (!file) return;
    await mutate(async () => {
      if (file.size > 8 * 1024 * 1024) throw new Error(t("Choose JSON up to 8 MB."));
      const parsed: unknown = JSON.parse(await file.text());
      if (!Array.isArray(parsed) || !parsed.length || parsed.length > 10000) throw new Error(t("Choose a JSON array with 1–10,000 packs."));
      // The original scraper exports several categories. Only Sample Packs enter this flow.
      const packs = parsed.filter(p => p && typeof p === "object" && (!p.category || p.category === "Sample Packs"));
      if (!packs.length) throw new Error(t("No Sample Packs found in this file."));
      for (let n = 0; n < packs.length; n += 1000) await remote("POST", "/v1/admin/sampledrive/import-json", { packs: packs.slice(n, n + 1000) });
      setStatus(`${t("Packs imported")}: ${packs.length}`); setOffset(0);
    });
  }
  function choose(value: Target) {
    setTarget(value); setDirect(value.direct); setRootId(value.job?.rootId ?? data?.roots.find(r => r.primary)?.id ?? data?.roots[0]?.id ?? "");
  }
  async function submit(e: React.FormEvent) {
    e.preventDefault(); if (!target) return;
    await mutate(async () => {
      if (target.job) await remote("POST", `/v1/admin/sampledrive/jobs/${target.job.id}/retry`, { directUrl: direct.trim() });
      else await remote("POST", "/v1/admin/sampledrive/import", { postId: target.postId, rootId, directUrl: direct.trim() });
      setTarget(null); notify(t("Pack queued. Keep the backend running until the Drive import completes."));
    });
  }
  const unavailable = busy || isUiPreview;
  return <section className="sampledrive settings-panel" aria-label="SampleDrive">
    <div className="panel">
      <div className="panel-heading"><div><FolderSync size={24} aria-hidden="true"/><div><h2>SampleDrive</h2><p>{t("Discover sample packs, then import selected ZIP/RAR archives into your Drive library.")}</p></div></div></div>
      <div className="source-actions">
        <button className="button primary" disabled={unavailable} onClick={() => void sync(1)}>{busy ? <LoaderCircle size={16} className="spin" aria-hidden="true"/> : <RefreshCw size={16} aria-hidden="true"/>}{t("Fetch latest packs")}</button>
        {nextPage > 1 && hasMore && <button className="button secondary" disabled={unavailable} onClick={() => void sync(nextPage)}>{t("Fetch more packs")} · {t("Page")} {nextPage}</button>}
        <label className={`button secondary upload-cover ${unavailable ? "disabled" : ""}`}><Upload size={16} aria-hidden="true"/>{t("Import scraper JSON")}<input type="file" aria-label={t("Import scraper JSON")} accept=".json,application/json" disabled={unavailable} onChange={e => { void importJson(e.target.files?.[0]); e.target.value = ""; }}/></label>
      </div>
      <p className="muted-text">{t("Packs are imported only when selected. The completed folder appears in your library after Drive indexing.")}</p>
      {!data?.connected && <p className="review-label">{t("Connect Google Drive and add an enabled source in Cloud sources before importing audio.")}</p>}
      <p className="muted-text" role="status" aria-live="polite">{busy ? t("Working…") : status}</p>
    </div>
    {error && <div className="inline-error" role="alert">{t(error)} <button className="text-button" onClick={() => void load(true)}>{t("Refresh")}</button></div>}
    <div className="panel sampledrive-packs" aria-busy={loading}>
      <div className="sampledrive-list-heading"><h2>{t("Available packs")} {data && <small>({data.total.toLocaleString()})</small>}</h2><label className="admin-search"><Search size={16} aria-hidden="true"/><input aria-label={t("Search SampleDrive packs")} placeholder={t("Search packs")} value={query} onChange={e => { setQuery(e.target.value); setOffset(0); }}/></label></div>
      <div className="source-actions"><button className="text-button" disabled={!data?.packs.length} onClick={() => exportPage(data!.packs, "json")}>{t("Export page JSON")}</button><button className="text-button" disabled={!data?.packs.length} onClick={() => exportPage(data!.packs, "csv")}>{t("Export page CSV")}</button></div>
      {!data?.packs.length && <p className="muted-text">{t(loading ? "Loading packs…" : "Fetch the latest packs or import the JSON produced by your scraper.")}</p>}
      {data?.packs.map(pack => {
        const job = data.jobs.find(j => j.postId === pack.id);
        const retry = job && ["failed", "cancelled"].includes(job.state);
        return <article className="sampledrive-pack" key={pack.id}><div><strong>{pack.title}</strong><span>{pack.size || t("Size unknown")} · #{pack.id}</span></div><button className="button secondary" disabled={unavailable || !data.connected || !data.roots.length || (!!job && !retry)} onClick={() => choose({ postId: pack.id, title: pack.title, direct: pack.direct, job: retry ? job : undefined })}><Download size={15} aria-hidden="true"/>{t(retry ? "Retry import" : job ? job.state === "complete" ? "Imported" : "In queue" : "Import to Drive")}</button></article>;
      })}
      <div className="admin-pagination"><span>{data?.total ? `${offset + 1}–${Math.min(offset + 50, data.total)} / ${data.total}` : "0"}</span><button className="icon-button" aria-label={t("Previous")} disabled={!offset || loading} onClick={() => setOffset(o => Math.max(0, o - 50))}><ChevronLeft size={18}/></button><button className="icon-button" aria-label={t("Next")} disabled={!data || offset + 50 >= data.total || loading} onClick={() => setOffset(o => o + 50)}><ChevronRight size={18}/></button></div>
    </div>
    {!!data?.jobs.length && <div className="panel sampledrive-jobs"><h2>{t("Pack import queue")}</h2>{data.jobs.map(job => <article className="sampledrive-job" key={job.id}><div className="sampledrive-job-heading"><strong>{job.title}</strong><span className="status-badge">{t(job.state)}</span></div><p className="muted-text">{t(job.phase)} · {job.completedFiles}/{job.totalFiles} {t("files")} · {bytes(job.uploadedBytes)} {t("uploaded")}</p>{job.phase === "download" && <><progress aria-label={`${t("Download progress")}: ${job.title}`} max={job.totalBytes || undefined} value={job.totalBytes ? job.downloadedBytes : undefined}/><p className="muted-text">{bytes(job.downloadedBytes)} / {job.totalBytes ? bytes(job.totalBytes) : t("Size unknown")}</p></>}{job.totalFiles > 0 && <progress aria-label={`${t("Import progress")}: ${job.title}`} max={job.totalFiles} value={job.completedFiles}/>}{job.error && <p className="inline-error">{t(job.error)}</p>}<div className="source-actions">{["failed", "cancelled"].includes(job.state) && <button className="button secondary" disabled={unavailable || !data.connected} onClick={() => choose({ postId: job.postId, title: job.title, direct: data.packs.find(p => p.id === job.postId)?.direct ?? "", job })}>{t("Retry import")}</button>}{["queued", "running"].includes(job.state) && job.phase !== "publish" && <button className="text-button" disabled={unavailable} onClick={() => void mutate(async () => { await remote("POST", `/v1/admin/sampledrive/jobs/${job.id}/cancel`, {}); })}>{t("Cancel import")}</button>}</div></article>)}</div>}
    <Sheet open={!!target} onOpenChange={open => { if (!busy && !open) setTarget(null); }} title={target?.job ? "Retry import" : "Import to Drive"}>
      {target && <form className="sampledrive-import" onSubmit={e => void submit(e)}><h3>{target.title}</h3>{data?.packs.find(p => p.id === target.postId)?.url && <label className="form-field">{t("Source post (copy to open in browser)")}<input readOnly value={data.packs.find(p => p.id === target.postId)!.url} onFocus={e => e.target.select()}/></label>}<label className="form-field">{t("Destination Drive source")}<select value={rootId} onChange={e => setRootId(e.target.value)} required disabled={busy || !!target.job}>{data?.roots.map(root => <option key={root.id} value={root.id}>{root.name}</option>)}</select></label><label className="form-field">{t("Direct ZIP/RAR URL (optional)")}<input type="url" value={direct} onChange={e => setDirect(e.target.value)} maxLength={8192} disabled={busy}/></label><p className="muted-text">{t("Leave blank to follow the source link. For hosts requiring a browser, login or CAPTCHA, paste a direct file URL here.")}</p><p className="muted-text">{t("ZIP/RAR up to 2 GiB; expanded files up to 20 GiB. Files are checked before the completed folder is moved into your source.")}</p>{error && <div className="inline-error" role="alert">{t(error)}</div>}<button className="button primary" disabled={unavailable || !rootId}>{busy ? <LoaderCircle size={16} className="spin"/> : <Download size={16}/>} {t(target.job ? "Retry import" : "Start import")}</button></form>}
    </Sheet>
  </section>;
}
