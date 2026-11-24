import { useCallback, useEffect, useRef, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { Check, ChevronLeft, ChevronRight, Cloud, Download, ExternalLink, FileSliders, GripVertical, Info, LoaderCircle, RefreshCw, SlidersHorizontal } from "lucide-react";
import { bytes, call, errorMessage } from "../../api";
import { t } from "../../i18n";
import type { Preset } from "../../types";
import { useDelivery } from "../../hooks/useDelivery";
import { PackArt } from "../../Waveform";
import { IconButton, Sheet } from "./Primitives";

type Notify = (message: string, error?: boolean) => void;
export function PresetsPage({ text, notify }: { text: string; notify: Notify }) {
  const [items, setItems] = useState<Preset[]>([]), [total, setTotal] = useState(0),
    [offset, setOffset] = useState(0), [presetType, setPresetType] = useState(""),
    [loading, setLoading] = useState(true), [syncing, setSyncing] = useState(false),
    [error, setError] = useState(""), [selected, setSelected] = useState<Preset | null>(null);
  const request = useRef(0), selectedRef = useRef(selected);
  selectedRef.current = selected;
  const refresh = useCallback(async () => {
    const id = ++request.current;
    setLoading(true);
    try {
      const result = await call<{ items: Preset[]; total: number }>("preset_search", { query: { text, presetType: presetType || undefined, offset, limit: 100 } });
      if (id !== request.current) return;
      setItems(result.items); setTotal(result.total); setError("");
      const updated = result.items.find((p) => p.id === selectedRef.current?.id);
      if (updated) setSelected(updated);
    } catch (e) { if (id === request.current) setError(errorMessage(e)); }
    finally { if (id === request.current) setLoading(false); }
  }, [text, presetType, offset]);
  const delivery = useDelivery(notify, refresh, call, "preset");
  useEffect(() => { setOffset(0); }, [text, presetType]);
  useEffect(() => {
    const timer = setTimeout(() => void refresh(), 150);
    return () => { clearTimeout(timer); request.current++; };
  }, [refresh]);
  useEffect(() => {
    if (!isTauri()) return;
    const subscription = listen("library-changed", () => void refresh());
    const timer=setInterval(()=>void refresh(),30000);
    return () => {clearInterval(timer); void subscription.then((stop) => stop()); };
  }, [refresh]);
  async function sync() {
    setSyncing(true);
    try { await call("sync_presets"); await refresh(); notify("Presets are up to date."); }
    catch (e) { notify(errorMessage(e), true); }
    finally { setSyncing(false); }
  }
  const fail = (e: unknown) => notify(errorMessage(e), true);
  return <section className="page-layout preset-page" aria-label={t("Preset library")}>
    <div className="page-heading">
      <div><div className="eyebrow">FL STUDIO</div><h1>{t("Presets")}</h1><p>{t("Your next chain, ready when you are.")}</p></div>
      <button className="button secondary" disabled={syncing} onClick={() => void sync()}>{syncing ? <LoaderCircle size={15} className="spin" /> : <RefreshCw size={15} />}{t("Sync presets")}</button>
    </div>
    <div className="info-card preset-note"><FileSliders size={22} /><div><strong>{t("A preset is a setup, not a sound.")}</strong><p>{t("Use .fst files in FL Studio. Required plugins must already be installed. No audio preview is generated.")}</p></div></div>
    <div className="library-toolbar"><div className="type-segments" role="group" aria-label={t("Preset type")}>{[["", "All"], ["mixer", "Mixer"], ["channel", "Channel"]].map(([value, label]) => <button key={value} aria-pressed={presetType === value} onClick={() => setPresetType(value)}>{t(label)}</button>)}</div><span className="muted-text">{total.toLocaleString()} {t("presets")}</span></div>
    {error ? <div className="empty-state" role="alert"><Cloud size={30} /><h2>{t("Could not load presets")}</h2><p>{error}</p><button className="button secondary" onClick={() => void refresh()}>{t("Try again")}</button></div> : loading && !items.length ? <div className="empty-state" role="status"><LoaderCircle className="spin" /><p>{t("Loading presets")}</p></div> : !items.length ? <div className="empty-state"><SlidersHorizontal size={32} /><h2>{t("No presets found")}</h2><p>{t("Presets from your Owner’s Drive folders appear here automatically.")}</p></div> : <div className="preset-list" aria-busy={loading}>
      {items.map((p) => { const transfer = delivery.transfers[p.id]; const active = delivery.preparing === p.id || (transfer && !["ready", "error"].includes(transfer.state)); return <article className={`preset-row ${selected?.id === p.id ? "selected" : ""}`} key={p.id}>
        <PackArt small color="amber" coverAssetId={p.coverAssetId} />
        <button className="preset-select" onClick={() => setSelected(p)}><strong>{p.name}</strong><span>{p.pack}</span><small>{t(p.presetType === "mixer" ? "Mixer" : p.presetType === "channel" ? "Channel" : "Unknown type")} · {p.pluginChain.length} {t("FX")} · {p.savedWithFlVersion ? `FL ${p.savedWithFlVersion}` : t("Version unknown")}</small></button>
        <span className={`availability ${p.ready ? "ready" : ""}`} title={t(p.ready ? "Ready to drag" : "Original on cloud")}>{active ? <LoaderCircle size={15} className="spin" /> : p.ready ? <Check size={15} /> : <Cloud size={15} />}<span>{t(p.ready ? "Ready" : "Cloud")}</span></span>
        <IconButton label={`${t("Preset details")}: ${p.name}`} onClick={() => setSelected(p)}><Info size={17} /></IconButton>
        <button className="drag-handle" aria-label={`${t("Drag to FL Studio")}: ${p.name}`} aria-describedby="preset-drag-help" onPointerDown={(e) => { if (e.button === 0) { e.preventDefault(); void delivery.drag(p); } }} onClick={(e) => { if (e.detail === 0) void delivery.prepare(p); }}><GripVertical size={18} /></button>
      </article>; })}
    </div>}
    <div className="library-footer"><span id="preset-drag-help">{t("Press Enter on the drag handle to prepare. Export is available in Preset details.")}</span>{total > 100 && <nav className="pagination" aria-label={t("Results pages")}><IconButton label="Previous" disabled={!offset || loading} onClick={() => setOffset(Math.max(0, offset - 100))}><ChevronLeft size={17} /></IconButton><span>{Math.floor(offset / 100) + 1} / {Math.ceil(total / 100)}</span><IconButton label="Next" disabled={offset + 100 >= total || loading} onClick={() => setOffset(offset + 100)}><ChevronRight size={17} /></IconButton></nav>}</div>
    <Sheet open={!!selected} onOpenChange={(open) => { if (!open) setSelected(null); }} title="Preset details" className="preset-sheet">
      {selected && <PresetDetails preset={selected} preparing={delivery.preparing === selected.id} onPrepare={() => void delivery.prepare(selected)} onDrag={() => void delivery.drag(selected)} onExport={() => void call("export_preset", { id: selected.id }).catch(fail)} onReveal={() => void call("reveal_preset", { id: selected.id }).catch(fail)} />}
    </Sheet>
  </section>;
}

export function PresetDetails({ preset: p, preparing, onPrepare, onDrag, onExport, onReveal }: { preset: Preset; preparing: boolean; onPrepare: () => void; onDrag: () => void; onExport: () => void; onReveal: () => void }) {
  return <section className="preset-details">
    <PackArt color="amber" name={p.pack} coverAssetId={p.coverAssetId} />
    <div className="inspector-title"><div><h2>{p.name}</h2><p className="muted-text">{p.pack}</p></div></div>
    <div className="inspector-controls"><button className="button secondary" disabled={preparing} onClick={onPrepare}>{preparing ? <LoaderCircle size={15} className="spin" /> : <Download size={15} />}{t("Prepare original")}</button><button className="button primary" onPointerDown={(e) => { if (e.button === 0) { e.preventDefault(); onDrag(); } }} onClick={(e) => { if (e.detail === 0) onPrepare(); }}><GripVertical size={16} />{t("Drag to FL Studio")}</button></div>
    <dl className="sample-properties">{[["Type", t(p.presetType === "mixer" ? "Mixer" : p.presetType === "channel" ? "Channel" : "Unknown type")], ["Saved with", p.savedWithFlVersion ? `FL Studio ${p.savedWithFlVersion}` : "—"], ["Inspection", t(p.inspectionStatus)], ["Size", bytes(p.size)]].map(([key, value]) => <div key={key}><dt>{t(key)}</dt><dd>{value}</dd></div>)}</dl>
    {p.inspectionStatus !== "complete" && <div className="info-card compact"><Info size={17} /><p>{t("Some preset details could not be read. The original file is unchanged.")}</p></div>}
    <div className="preset-chain"><h3>{t("FX chain")}</h3><p className="muted-text">{t("Original slot order, including repeated plugins.")}</p>{p.pluginChain.length ? <ol>{p.pluginChain.map((plugin, i) => <li key={`${plugin.slot}-${i}`}><span className="slot-number" aria-label={`${t("Slot")} ${plugin.slot + 1}`}>{String(plugin.slot + 1).padStart(2, "0")}</span><div><strong>{plugin.name}</strong><small>{t(plugin.pluginKind)}</small></div></li>)}</ol> : <p className="muted-text">{t("No readable FX chain")}</p>}</div>
    {!!p.emptySlots?.length && <p className="muted-text">{t("Empty slots")}: {p.emptySlots.map(slot=>slot+1).join(", ")}</p>}
    <div className="preset-requirements"><h3>{t("Required plugins")}</h3>{p.requiredPlugins.length ? <ul>{p.requiredPlugins.map((plugin) => <li key={plugin}>{plugin}</li>)}</ul> : <p className="muted-text">{t("Plugin requirements unavailable")}</p>}<p className="muted-text">{t("The app does not install or run plugins. Check these in FL Studio before using the preset.")}</p></div>
    {!!p.tags.length && <div className="inspector-tags"><h3>{t("Tags")}</h3><div>{p.tags.map((tag) => <span className="status-badge" key={tag}>{tag}</span>)}</div></div>}
    <div className="inspector-footer"><button className="text-button" onClick={onExport}><Download size={15} />{t("Export original")}</button>{p.ready && <button className="text-button" onClick={onReveal}><ExternalLink size={15} />{t("Show in Finder")}</button>}<code>{p.filename}</code><p>{t("Files you use stay in your permanent library, even offline.")}</p></div>
  </section>;
}
