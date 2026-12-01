import { readCached } from "../../lib/remoteCache";
import { useCallback, useEffect, useState } from "react";
import { ImagePlus, RefreshCw, Search, LoaderCircle } from "lucide-react";
import { remote, errorMessage, isUiPreview } from "../../lib/api";
import { PackArt } from "../../components/ui/Waveform";
import { Alert } from "./Alert";
interface Pack {id:string;title:string;state:string;error:string;coverAssetId:string;source:string}
interface Candidate {url:string;title:string;source:string;preview?:string}
const coverStates: Record<string, string> = {
  missing: "ยังไม่มีปกยืนยัน",
  verified: "ยืนยันจากผู้ผลิตแล้ว",
  archive: "ปกจาก ZIP ต้นทาง",
  drive: "ปกจาก Drive",
  review: "รอตรวจภาพ",
  ready: "รอตรวจภาพเดิม",
  searching: "กำลังค้นภาพ",
  local: "กำลังตรวจปกจาก Drive",
  failed: "ยังค้นภาพไม่สำเร็จ",
};
function sourceLink(value: string): string | undefined {
  try {
    const url = new URL(value);
    return url.protocol === "https:" ? url.href : undefined;
  } catch {
    return undefined;
  }
}
export function CoverSearch(){
 const [data,setData]=useState<{configured:boolean;states:Record<string,number>;packs:Pack[]}>(()=>{const c=readCached<{configured:boolean;states?:Record<string,number>;packs?:Pack[]}>("/v1/admin/cover-search")?.data;return c?{...c,packs:c.packs??[],states:c.states??{}}:{configured:false,states:{},packs:[]};}),[key,setKey]=useState(""),[busy,setBusy]=useState(false),[error,setError]=useState(""),[selected,setSelected]=useState<Pack|null>(null),[candidates,setCandidates]=useState<Candidate[]>([]);
 const load=useCallback(async()=>{try{const d=await remote<typeof data>("GET","/v1/admin/cover-search");setData({...d,packs:d.packs??[],states:d.states??{}});}catch(e){setError(errorMessage(e));}},[]);
 useEffect(()=>{void load();const t=setInterval(()=>void load(),10000);return()=>clearInterval(t);},[load]);
 async function action(action:string,pack?:Pack,url?:string){setBusy(true);setError("");try{const result=await remote<{candidates?:Candidate[];url?:string}>("POST","/v1/admin/cover-search/jobs",{action,packId:pack?.id,imageUrl:url});if(action==="candidates"){setSelected(pack!);setCandidates(result.candidates??[]);}if(action==="preview")setCandidates(c=>c.map(i=>i.url===url?{...i,preview:result.url}:i));await load();}catch(e){setError(errorMessage(e));}finally{setBusy(false);}}
 return <section className="cover-dashboard"><div className="owner-section-title"><ImagePlus size={24}/><div><h2>ปกแพ็กเสียง</h2><p>ใช้ปกจากโฟลเดอร์หรือ ZIP ต้นทาง ผลค้นภาพต้องตรวจตรงชื่อและรุ่นก่อนใช้</p></div></div><div className="owner-metrics">{[["มีปกแล้ว",data.packs.filter(p=>!!p.coverAssetId).length],["ยังไม่มีปก",data.packs.filter(p=>!p.coverAssetId).length],["ค้นไม่สำเร็จ",data.states.failed??0]].map(([label,n])=><article className="panel" key={label}><span>{label}</span><strong>{n}</strong></article>)}</div>{error&&<Alert title="จัดการปกไม่สำเร็จ" tone="error">{error}</Alert>}<div className="source-actions"><button className="button primary" disabled={busy||isUiPreview||!data.configured} onClick={()=>void action("search")}>{busy?<LoaderCircle size={16} className="spin"/>:<Search size={16}/>}ค้นภาพรอตรวจ</button><button className="button secondary" disabled={busy||isUiPreview} onClick={()=>void action("retry")}><RefreshCw size={16}/>ลองรายการติดขัดใหม่</button></div><p className="muted-text">{data.configured?"เชื่อม Serper แล้ว":"ยังไม่ได้เชื่อม Serper — ปกจากโฟลเดอร์และการอัปโหลดเองใช้ได้ตามปกติ"} · สูงสุด 25 การค้นต่อวัน</p>
 <details className="panel"><summary>ตั้งค่าบริการค้นภาพ</summary><form className="settings-panel" onSubmit={async e=>{e.preventDefault();setBusy(true);try{await remote("POST","/v1/admin/cover-search",{apiKey:key.trim()});setKey("");await load();}catch(e){setError(errorMessage(e));}finally{setBusy(false);}}}><p><a href="https://serper.dev" target="_blank" rel="noreferrer">สมัคร Serper</a></p><label className="form-field">Serper API key<input type="password" autoComplete="off" minLength={16} required value={key} onChange={e=>setKey(e.target.value)}/></label><button className="button secondary" disabled={busy||isUiPreview}>บันทึกการเชื่อมต่อ</button></form></details>
 {data.packs.map(p=><article className="managed-pack-row" key={p.id}><div className="source-actions"><PackArt small name={p.title} coverAssetId={p.coverAssetId||undefined}/><strong>{p.title}</strong><span>{p.coverAssetId && ["missing", "local", "review"].includes(p.state) ? "มีปกในคลัง" : coverStates[p.state] ?? "รอตรวจภาพ"}</span>{sourceLink(p.source) && <a href={sourceLink(p.source)} target="_blank" rel="noreferrer">ที่มาของปก</a>}</div>{p.error&&<p>{p.error}</p>}<div className="source-actions"><button className="button secondary" disabled={busy||isUiPreview} onClick={()=>void action("candidates",p)}>ดูผลค้นภาพ</button><label className="button secondary upload-cover">อัปโหลดปก<input type="file" accept="image/png,image/jpeg,image/webp" disabled={busy||isUiPreview} onChange={async e=>{const file=e.target.files?.[0];if(!file)return;setBusy(true);try{if(file.size>10*1024*1024)throw Error("เลือกภาพไม่เกิน 10 MB");const content=await file.arrayBuffer();let base64="";const bytes=new Uint8Array(content);for(let i=0;i<bytes.length;i+=8192)base64+=String.fromCharCode(...bytes.subarray(i,i+8192));const cover=await remote<{coverAssetId:string}>("POST","/v1/admin/covers",{data:btoa(base64)});await remote("PUT",`/v1/admin/packs/${p.id}/cover`,cover);await load();}catch(error){setError(errorMessage(error));}finally{setBusy(false);}}}/></label><button className="text-button" disabled={busy||isUiPreview} onClick={async()=>{setBusy(true);try{await remote("PUT",`/v1/admin/packs/${p.id}/cover`,{coverAssetId:null});await load();}catch(e){setError(errorMessage(e));}finally{setBusy(false);}}}>คืนปกอัตโนมัติ</button></div></article>)}
 {selected&&<section className="panel"><h3>ภาพรอตรวจของ {selected.title}</h3>{!candidates.length&&<p>ยังไม่มีผลค้นภาพสำหรับแพ็กนี้</p>}<div className="cover-candidates">{candidates.map(c=><article key={c.url}>{c.preview&&<img src={c.preview} width={128} height={128} alt={c.title}/>}<p>{c.title}</p><button className="button secondary" disabled={busy} onClick={()=>void action("preview",selected,c.url)}>ดูภาพ</button><button className="button secondary" disabled={busy} onClick={()=>void action("select",selected,c.url)}>ยืนยันว่าตรงแพ็ก</button>{sourceLink(c.source) && <a href={sourceLink(c.source)} target="_blank" rel="noreferrer">แหล่งที่มา</a>}</article>)}</div></section>}
 </section>;
}
