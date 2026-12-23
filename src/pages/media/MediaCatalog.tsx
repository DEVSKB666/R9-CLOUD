import { useCallback, useEffect, useRef, useState } from "react";
import { BlurText, CountUp, GlareHover } from "../../components/reactbits";
import { useVirtualizer } from "@tanstack/react-virtual";
import { AudioWaveform, Check, ChevronLeft, ChevronRight, Download, FileMusic, FolderOpen, GripVertical, ListMusic, Music2, Piano, Pin, SlidersHorizontal, X } from "lucide-react";
import { bytes, errorMessage, remote } from "../../lib/api";
import { readCached } from "../../lib/remoteCache";
import { useDelivery } from "../../hooks/useDelivery";
import { requireAccount } from "../../lib/account";
import type { Workspace } from "../../hooks/useWorkspace";
import { t } from "../../lib/i18n";
import { IconButton } from "../../components/ui/Primitives";
import { MidiRoll } from "./MidiRoll";
import type { MidiPreview } from "./midiTimeline";

interface Asset {
  id: string;
  version: string;
  packId: string;
  pack: string;
  filename: string;
  folderPath: string;
  plugin: string;
  bytes: number;
  thumbnail: [number, number][];
}
interface PresetPreview {
  format?: string;
  pluginId?: string;
  formatVersion?: number;
  savedWithFlVersion?: string;
  pluginChain?: { slot: number; name: string; pluginKind: string }[];
}
interface Detail {
  version: string;
  previewState: string;
  preview: (MidiPreview & PresetPreview) | null;
}
const plugins: Record<string, string> = {
  "": "All",
  "fl-studio": "FL Studio",
  serum: "Serum",
  sylenth1: "Sylenth1",
  other: "Other presets",
};

function useDetail(id: string, version: string) {
  const [result, setResult] = useState<{id:string; data: Detail} | null>(null);
  const [failure, setFailure] = useState<{id:string; message:string} | null>(null);
  useEffect(() => {
    if (!id) return;
    let disposed = false;
    let timer: ReturnType<typeof setTimeout>;
    async function load() {
      try {
        const data = await remote<Detail>("GET", `/v1/catalog/extras/${id}`);
        if (disposed) return;
        setResult({id, data});
        setFailure(null);
        if (data.previewState === "pending") timer = setTimeout(load, 1800);
      } catch (error) {
        if (!disposed) setFailure({id, message:errorMessage(error)});
      }
    }
    void load();
    return () => { disposed = true; clearTimeout(timer); };
  }, [id, version]);
  return { detail: result?.id === id && result.data.version === version ? result.data : null,
    error: failure?.id === id ? failure.message : "" };
}

function Thumbnail({notes}: {notes: Asset["thumbnail"]}) {
  const visible = notes.slice(0, 48);
  const pitches = visible.map(([, pitch]) => pitch);
  const low = Math.min(...pitches);
  const high = Math.max(...pitches);
  const span = Math.max(8, high - low);
  const middle = (low + high) / 2;
  const path = visible.map(([time, pitch]) => {
    const x = 6 + 53 * Math.min(1, Math.max(0, time));
    const y = 22 - 29 * (pitch - middle) / span;
    return `M${x.toFixed(1)} ${y.toFixed(1)}h3.8`;
  }).join("");
  return <svg className="midi-thumbnail" viewBox="0 0 68 44" aria-hidden="true" focusable="false">
    <path className="midi-thumbnail-grid" d="M6 7H62M6 17H62M6 27H62M6 37H62M18 6V38M34 6V38M50 6V38" />
    <path className="midi-thumbnail-notes" d={path} />
  </svg>;
}

function MidiIllustration() {
  return <svg className="media-midi-illustration" viewBox="0 0 224 84" aria-hidden="true" focusable="false">
    <rect className="media-midi-frame" x="1" y="1" width="222" height="82" rx="12" />
    <path className="media-midi-grid" d="M27 2V82M63 10V74M101 10V74M139 10V74M177 10V74M214 10V74M2 21H222M2 42H222M2 63H222" />
    <path className="media-midi-keys" d="M2 16H16M2 33H16M2 58H16M2 72H16" />
    <g className="media-midi-phrase">
      <rect x="39" y="56" width="32" height="7" rx="3.5" />
      <rect x="54" y="36" width="32" height="7" rx="3.5" />
      <rect x="81" y="46" width="29" height="7" rx="3.5" />
      <rect x="104" y="25" width="44" height="7" rx="3.5" />
      <rect x="128" y="46" width="31" height="7" rx="3.5" />
      <rect x="155" y="15" width="27" height="7" rx="3.5" />
      <rect x="177" y="35" width="34" height="7" rx="3.5" />
      <rect x="188" y="56" width="23" height="7" rx="3.5" />
    </g>
    <path className="media-midi-scan" d="M34 10V74" />
  </svg>;
}

export function PackMediaTabs({w}: {w:Workspace}) {
  if(!w.pack)return null;
  return <nav className="media-pack-tabs" aria-label={t("Pack contents")}>
    {([["library","Samples",AudioWaveform],["midi","MIDI",Piano],["presets","Presets",SlidersHorizontal]] as const).map(([page,label,Icon])=>
      <button type="button" key={page} aria-current={w.page===page?"page":undefined}
        onClick={()=>w.setPackView(page)}><Icon size={15} aria-hidden="true" />{t(label)}</button>)}
  </nav>;
}

export function MediaCatalogPage({w,kind}: {w:Workspace;kind:"midi"|"preset"}) {
  const [plugin,setPlugin]=useState("");
  const [assets,setAssets]=useState<Asset[]>([]);
  const [cursors,setCursors]=useState([""]);
  const [next,setNext]=useState<string|null>(null);
  const [selected,setSelected]=useState<Asset|null>(null);
  const [reference,setReference]=useState<Asset|null>(null);
  const [loading,setLoading]=useState(true);
  const [error,setError]=useState("");
  const scroll=useRef<HTMLDivElement>(null);
  const generation=useRef(0);
  const cursor=cursors.at(-1)??"";
  const search=w.search.trim();
  const pack=w.pack??"";
  const refresh=useCallback(async()=>{
    const request=++generation.current;
    setLoading(true);
    const params=new URLSearchParams({kind,q:search,packId:pack,plugin,cursor});
    const path=`/v1/catalog/assets?${params}`;
    const show=(data:{items:Asset[];nextCursor:string|null})=>{
      setAssets(data.items);
      setNext(data.nextCursor);
      setSelected(old => data.items.find(item => item.id === old?.id) ?? data.items[0] ?? null);
    };
    // The last list seen for this view shows at once (and offline); the server's answer replaces it.
    const cached=readCached<{items:Asset[];nextCursor:string|null}>(path);
    if(cached) show(cached.data);
    try {
      const data=await remote<{items:Asset[];nextCursor:string|null}>("GET",path);
      if(generation.current!==request)return;
      show(data);
      setError("");
    } catch(failure) {
      if(generation.current===request && !cached) setError(errorMessage(failure));
    } finally {if(generation.current===request)setLoading(false);}
  },[kind,search,pack,plugin,cursor]);
  useEffect(()=>{
    setCursors([""]);
    setSelected(null);
    setReference(null);
  },[kind,search,pack,plugin]);
  useEffect(()=>{
    const timer=setTimeout(()=>void refresh(),120);
    const periodic=setInterval(()=>{if(document.visibilityState==="visible")void refresh();},20_000);
    return ()=>{clearTimeout(timer);clearInterval(periodic);generation.current++;};
  },[refresh]);
  useEffect(()=>{scroll.current?.scrollTo({top:0});},[cursor,pack,search,kind,plugin]);
  const assetKey = useCallback((index: number) => assets[index]?.id ?? index, [assets]);
  const rows=useVirtualizer({count:assets.length,getScrollElement:()=>scroll.current,
    estimateSize:()=>82,getItemKey:assetKey,paddingStart:8,paddingEnd:8,gap:5,overscan:5});
  // Guests see what is there; the notes and settings inside a file need an account.
  const guest=!w.session.authenticated;
  const {detail,error:detailError}=useDetail(guest?"":selected?.id??"",selected?.version??"");
  const {detail:referenceDetail}=useDetail(guest?"":reference?.id??"",reference?.version??"");
  const delivery=useDelivery(w.notify,refresh,undefined,"preset");
  const midi=detail?.preview?.ticksPerBeat ? detail.preview : undefined;
  const other=reference?.id!==selected?.id && referenceDetail?.preview?.ticksPerBeat ? referenceDetail.preview : undefined;
  const preset=detail?.preview;
  const owner=w.session.role==="owner";
  const showInitialLoading = loading && assets.length === 0;
  const CatalogIcon = kind === "midi" ? Music2 : SlidersHorizontal;
  return <section className="media-catalog" aria-label={t(kind==="midi"?"MIDI library":"Preset library")}>
    <header className="media-catalog-heading">
      <div className="media-heading-copy">
        <span className="media-heading-icon"><CatalogIcon size={24} aria-hidden="true" /></span>
        <div>
          <BlurText key={kind} text={t(kind==="midi"?"MIDI":"Presets")} />
          {pack&&<p>{w.packs.find(p=>p.id===pack)?.name??selected?.pack??t("Sample pack")}</p>}
        </div>
      </div>
      {kind === "midi" && <MidiIllustration />}
      <PackMediaTabs w={w}/>
    </header>
    {kind==="preset"&&<div className="media-plugin-tabs" role="group" aria-label={t("Plugin")}>
      {Object.entries(plugins).map(([value,label])=><button type="button" key={value} aria-pressed={plugin===value}
        onClick={()=>setPlugin(value)}>{t(label)}</button>)}
    </div>}
    <div className="media-catalog-grid">
      <div className="media-catalog-index">
        <div className="media-index-header">
          <h2>{kind === "midi" ? <ListMusic size={17} aria-hidden="true" /> : <SlidersHorizontal size={17} aria-hidden="true" />}
            {t(kind==="midi"?"MIDI files":"Presets")}</h2>
          <span className="media-index-count" aria-live="polite">
            {showInitialLoading ? t("Loading…") : <CountUp to={assets.length} duration={0.8} />}
          </span>
        </div>
        <div className="media-catalog-list" ref={scroll} aria-busy={loading}>
          {error?<p role="alert" className="media-index-message">{error} <button className="text-button" onClick={()=>void refresh()}>{t("Try again")}</button></p>:
            showInitialLoading ? <div className="media-index-skeleton" aria-hidden="true">
              {[0, 1, 2, 3].map(index => <span key={index}><i /><i /></span>)}
            </div> : !assets.length ? <p className="media-index-message">{t("No matching files")}</p> : null}
          <div style={{height:rows.getTotalSize(),position:"relative"}}>
            {rows.getVirtualItems().map(row=>{
              const asset=assets[row.index];
              const active = selected?.id === asset.id;
              const pinned = reference?.id === asset.id;
              const location = pack && asset.folderPath ? asset.folderPath.split("/").at(-1) : asset.pack;
              return <button type="button" className="media-catalog-row" key={row.key} aria-pressed={active}
                ref={rows.measureElement} data-index={row.index}
                onClick={()=>setSelected(asset)} style={{transform:`translateY(${row.start}px)`}}>
                {kind==="midi"&&asset.thumbnail?.length?<GlareHover className="media-thumb-glare"><Thumbnail notes={asset.thumbnail}/></GlareHover>:
                  <span className="media-file-icon" aria-hidden="true">{kind==="midi"?<FileMusic size={20}/>:<SlidersHorizontal size={20}/>}</span>}
                <span className="media-row-text">
                  <strong>{asset.filename}</strong>
                  {location && <small><FolderOpen size={13} aria-hidden="true" /><span>{location}</span></small>}
                </span>
                <span className="media-row-trailing">
                  {pinned ? <Pin size={13} aria-label={t("Reference B")}/> : active ? <Check size={15} aria-hidden="true" /> : null}
                </span>
              </button>;
            })}
          </div>
        </div>
        <nav className="media-index-footer" aria-label={t("Results pages")}>
          <IconButton label="Previous" disabled={cursors.length<2||loading} onClick={()=>setCursors(p=>p.slice(0,-1))}><ChevronLeft size={18}/></IconButton>
          <span>{t("Page")} {cursors.length}</span>
          <IconButton label="Next" disabled={!next||loading} onClick={()=>{if(next)setCursors(p=>[...p,next]);}}><ChevronRight size={18}/></IconButton>
        </nav>
      </div>
      <div className="media-catalog-detail">
        {selected?<div className="media-detail-selection" key={selected.id}><header className="media-detail-heading">
          <div className="media-detail-title">
            <span className="media-file-icon" aria-hidden="true">{kind === "midi" ? <FileMusic size={22} /> : <SlidersHorizontal size={22} />}</span>
            <div>
              <h2>{selected.filename}</h2>
              <div className="media-detail-location">
                <button className="text-button media-pack-link" onClick={()=>w.openPack(selected.packId)}>
                  <FolderOpen size={14} aria-hidden="true"/>{selected.pack}
                </button>
                {selected.folderPath && <small><ChevronRight size={13} aria-hidden="true" />{selected.folderPath}</small>}
              </div>
            </div>
          </div>
          <span className="media-detail-size">{bytes(selected.bytes)}</span>
        </header>
        {kind==="midi"&&<div className="media-compare">
          <span><strong>A</strong> {selected.filename}</span>
          {reference?<span className="media-reference"><strong>B</strong> {reference.filename}<IconButton label="Clear MIDI reference" onClick={()=>setReference(null)}><X size={15}/></IconButton></span>:
            <button className="button secondary" disabled={!midi} onClick={()=>setReference(selected)}><Pin size={14}/>{t("Pin as reference B")}</button>}
        </div>}
        {guest?<p className="media-index-message">{t("Sign in to see what is inside this file")} <button className="text-button" onClick={()=>requireAccount()}>{t("Sign in")}</button></p>:
          detailError?<p role="alert" className="media-index-message">{detailError}</p>:
          !detail||detail.previewState==="pending"?<p className="media-index-message" role="status">{t("Preparing file details")}</p>:
          kind==="midi"?midi?<MidiRoll key={selected.id} a={midi} b={other} label={selected.filename} reference={other?reference?.filename:undefined}/>:
            <p className="media-index-message">{t("MIDI preview unavailable")}</p>:
            <section className="media-preset-detail">
              <h3>{t(plugins[selected.plugin]??"Other presets")}</h3>
              <dl className="media-preset-facts">
                {preset?.format&&<div><dt>{t("Format")}</dt><dd>{preset.format.toUpperCase()}</dd></div>}
                {preset?.pluginId&&<div><dt>{t("Plugin ID")}</dt><dd>{preset.pluginId}</dd></div>}
                {preset?.formatVersion!==undefined&&<div><dt>{t("Version")}</dt><dd>{preset.formatVersion}</dd></div>}
                {preset?.savedWithFlVersion&&<div><dt>FL Studio</dt><dd>{preset.savedWithFlVersion}</dd></div>}
              </dl>
              {!!preset?.pluginChain?.length&&<ol className="media-plugin-chain" aria-label={t("FX chain")}>{preset.pluginChain.map((slot,i)=><li key={`${slot.slot}:${i}`}>
                <span>{slot.slot+1}</span><div><strong>{slot.name}</strong><small>{t(slot.pluginKind)}</small></div>
              </li>)}</ol>}
              {owner&&selected.plugin!=="fl-studio"&&<label className="form-field">{t("Plugin")}
                <select value={selected.plugin} onChange={async event=>{
                  try {await remote("PATCH",`/v1/catalog/extras/${selected.id}`,{plugin:event.target.value});await refresh();}
                  catch(error){w.fail(error);}
                }}>{Object.entries(plugins).filter(([key])=>key&&key!=="fl-studio").map(([value,label])=><option key={value} value={value}>{t(label)}</option>)}</select></label>}
            </section>}
        <footer className="media-detail-actions">
          <button className="button secondary" disabled={delivery.preparing===selected.id} onClick={()=>void delivery.prepare(selected)}><Download size={16}/>{t("Prepare original")}</button>
          <button className="button primary" onPointerDown={event=>{if(event.button===0){event.preventDefault();void delivery.drag(selected);}}}
            onClick={event=>{if(event.detail===0)void delivery.prepare(selected);}}><GripVertical size={16}/>{t("Drag to DAW")}</button>
        </footer></div>:<div className="media-detail-empty">
          <span className="media-heading-icon"><CatalogIcon size={25} aria-hidden="true" /></span>
          <p>{t("Select a file to view its details")}</p>
        </div>}
      </div>
    </div>
  </section>;
}
