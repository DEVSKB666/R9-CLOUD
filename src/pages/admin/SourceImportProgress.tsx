import { readCached } from "../../lib/remoteCache";
import { useCallback, useEffect, useRef, useState } from "react";
import { AlertCircle, Check, CheckCircle2, ChevronDown, Cloud, FileArchive, FolderSearch, ListChecks, LoaderCircle, LockKeyhole, Pause, RefreshCw, WifiOff } from "lucide-react";
import { errorMessage, isUiPreview, remote } from "../../lib/api";
export interface ImportPack { id:string;name:string;kind:"folder"|"zip";total:number|null;completed:number;known:boolean;errors:number }
export interface ImportRoot { id:string;name:string;enabled:boolean;phase:string;known:boolean;total:number|null;discovered:number;completed:number;pending:number;errors:number;foldersDone:number;foldersDiscovered:number;unknownArchives:number;ignoredArchives:number;packs:ImportPack[] }
export interface ImportSnapshot {checkedAt:number;roots:ImportRoot[]}
interface WorkerStatus { lastChecked:number|null; queuedPages:number; watchActive:boolean; reauthorizationRequired:boolean; folders:Record<string,number> }
const number=(v:number)=>v.toLocaleString("en-US");
const percent=(done:number,total:number)=>Math.floor(Math.min(1,done/total)*1000)/10;
function Bar({done,total,label,active,indeterminateLabel="กำลังค้นหา ยังไม่ทราบจำนวนทั้งหมด"}:{done:number;total:number|null;label:string;active?:boolean;indeterminateLabel?:string}){
 const known=total!==null;const maximum=total&&total>0?total:1;
 return <div className={`import-meter ${!known?"is-indeterminate":""} ${active?"is-active":""}`} role="progressbar" aria-label={label} aria-valuemin={known?0:undefined} aria-valuemax={known?maximum:undefined} aria-valuenow={known?done:undefined} aria-valuetext={known?`${number(done)} จาก ${number(total??0)} เสียง`:indeterminateLabel}><span style={known?{transform:`scaleX(${Math.min(1,done/maximum)})`}:undefined}/></div>;
}
const labels:Record<string,string>={discovering:"กำลังค้นหาทุกโฟลเดอร์",'reading-archives':"กำลังอ่านรายการเสียงใน ZIP",publishing:"กำลังเพิ่มรายการเข้าคลัง",complete:"นำเข้ารายการครบแล้ว",attention:"มีรายการที่กำลังลองใหม่",paused:"พักการนำเข้าอัตโนมัติ",empty:"ไม่พบไฟล์เสียงที่รองรับ"};
export function ImportProgressView({snapshot,error,receivedAt=0,stale=false,refresh}:{snapshot:ImportSnapshot|null;error?:string;receivedAt?:number;stale?:boolean;refresh:()=>void}){
 const roots=snapshot?.roots??[];const active=roots.filter(r=>r.enabled);const packs=active.flatMap(r=>r.packs);
 const known=active.length>0&&active.every(r=>r.known&&r.total!==null);
 const total=known?active.reduce((n,r)=>n+(r.total??0),0):null;
 const completed=active.reduce((n,r)=>n+r.completed,0);const discovered=active.reduce((n,r)=>n+r.discovered,0);
 const errors=active.reduce((n,r)=>n+r.errors,0);const completePacks=packs.filter(p=>p.known&&p.total!==null&&p.completed===p.total&&!p.errors).length;
 const phase=!snapshot?"loading":!active.length?(roots.length?"paused":"empty"):errors?"attention":active.some(r=>!r.known)?(active.some(r=>r.phase==="discovering")?"discovering":"reading-archives"):active.every(r=>r.phase==="complete"||r.phase==="empty")?(total?"complete":"empty"):"publishing";
 const needsLogin=/sign in|unauthenticated|http 401|session.*expired/i.test(error??"");
 const unavailable=Boolean(error)||stale;
 const complete=phase==="complete";const working=active.length>0&&!complete&&phase!=="empty";
 const Icon=needsLogin?LockKeyhole:unavailable?WifiOff:complete?CheckCircle2:phase==="paused"?Pause:phase==="discovering"?FolderSearch:phase==="attention"?AlertCircle:Cloud;
 return <section className="panel live-import" aria-label="ความคืบหน้าการนำเข้าเสียง" data-phase={phase}>
  <header className="live-import-heading"><div className="live-import-title"><span className="live-import-icon"><Icon size={22} aria-hidden="true"/></span><div><h2>เติมคลังเสียงอัตโนมัติ</h2><p>{active.length?`${active.map(r=>r.name).join(" · ")} · ${packs.length} แพ็กที่พบ`:"ทุกโฟลเดอร์ · ทุกแพ็ก · ไม่ต้องเปิดคิวค้างไว้"}</p></div></div><span className={`import-live-badge ${unavailable?"is-offline":""}`}><i aria-hidden="true"/>{isUiPreview?"ตัวอย่าง UI":needsLogin?"เข้าสู่ระบบใหม่":error?"รอเชื่อมต่อ":stale?"ข้อมูลอาจล่าช้า":receivedAt?`อัปเดต ${new Date(receivedAt).toLocaleTimeString("th-TH",{hour12:false})}`:"กำลังเชื่อมต่อ"}</span></header>
  <div className="live-import-summary"><div><span className="import-phase" role="status">{working&&!unavailable&&<LoaderCircle size={15} className="spin" aria-hidden="true"/>}{labels[phase]??"กำลังรับสถานะจากเซิร์ฟเวอร์"}</span><div className="import-counter"><strong>{number(completed)}</strong><span>/ {total!==null?number(total):"กำลังนับทั้งหมด"}</span><small>เสียง</small></div></div><strong className="import-percentage">{total&&known?`${percent(completed,total)}%`:complete?"100%":"—"}</strong></div>
  <Bar done={completed} total={total} label="ความคืบหน้าการตรวจสอบและนำเข้า" indeterminateLabel={labels[phase]??"กำลังรับสถานะ"} active={working&&!unavailable}/>
  <div className="import-metrics"><div><Check size={15} aria-hidden="true"/><span>ตรวจสอบและนำเข้าแล้ว</span><strong>{number(completed)}</strong></div><div><ListChecks size={15} aria-hidden="true"/><span>{known?"เหลือในคิว":"ไฟล์เสียงที่พบ"}</span><strong>{number(known?Math.max(0,(total??0)-completed):discovered)}</strong></div><div><FileArchive size={15} aria-hidden="true"/><span>แพ็กที่เสร็จ</span><strong>{completePacks} <small>/ {packs.length}</small></strong></div></div>
  {!known&&working&&<p className="import-explanation">กำลังค้นหา {number(active.reduce((n,r)=>n+r.foldersDone,0))} โฟลเดอร์แล้ว · จะแสดงเปอร์เซ็นต์เมื่อทราบยอดทั้งหมด ไม่ประมาณจำนวนที่ยังค้นไม่พบ</p>}
  {unavailable&&<div className="import-connection-error"><Icon size={16} aria-hidden="true"/><span>{needsLogin?"เซสชันหมดอายุ · เข้าสู่ระบบใหม่ในเมนูบัญชีเพื่อดูสถานะ":snapshot?"อัปเดตสถานะไม่ได้ · แสดงค่าล่าสุดที่ได้รับ":"ยังเชื่อมต่อสถานะการนำเข้าไม่ได้"}</span><button type="button" className="text-button" onClick={refresh}><RefreshCw size={14} aria-hidden="true"/>ลองใหม่</button>{error&&!needsLogin&&<small>{error}</small>}</div>}
  {errors>0&&<p className="import-explanation import-warning"><AlertCircle size={14} aria-hidden="true"/>{number(errors)} รายการกำลังรอลองใหม่ · รายการอื่นยังทำงานต่อ</p>}
  {packs.length>0&&<details className="import-pack-details"><summary>ดูความคืบหน้าทุกแพ็ก <span>{completePacks}/{packs.length}</span><ChevronDown size={16} aria-hidden="true"/></summary><div className="import-pack-list">{active.map(root=>root.packs.map(pack=><article className="import-pack" key={`${root.id}:${pack.id}`}><div className="import-pack-heading"><span>{pack.kind==="zip"?<FileArchive size={17} aria-hidden="true"/>:<FolderSearch size={17} aria-hidden="true"/>}<strong>{pack.name}</strong></span><small>{pack.known&&pack.total!==null&&pack.completed===pack.total&&!pack.errors?<><CheckCircle2 size={14} aria-hidden="true"/>ครบแล้ว</>:pack.errors?"กำลังลองใหม่":"กำลังดำเนินการ"}</small></div><Bar done={pack.completed} total={pack.known?pack.total:null} label={`ความคืบหน้า ${pack.name}`} active={working&&!unavailable}/><div className="import-pack-count"><span>{number(pack.completed)} / {pack.known&&pack.total!==null?number(pack.total):"กำลังนับ"} เสียง</span><span>{pack.known&&pack.total?`${percent(pack.completed,pack.total)}%`:""}</span></div></article>))}</div></details>}
  <footer className="import-footnote">นับรายการเสียงที่ตรวจสอบและเพิ่มในคลัง · คลื่นเสียงและข้อมูลวิเคราะห์จะตามมาภายหลัง</footer>
 </section>;
}
export function SourceImportProgress(){
 const [snapshot,setSnapshot]=useState<ImportSnapshot|null>(()=>readCached<ImportSnapshot>("/v1/admin/sources/progress")?.data??null),[error,setError]=useState(""),[receivedAt,setReceivedAt]=useState(0),[now,setNow]=useState(Date.now());
 const mounted=useRef(false),inFlight=useRef(false),revision=useRef(0),failures=useRef(0),hasSnapshot=useRef(false);
 const load=useCallback(async()=>{
  if(inFlight.current||document.visibilityState==="hidden")return;
  inFlight.current=true;const request=revision.current;
  try{const value=await remote<ImportSnapshot>("GET","/v1/admin/sources/progress");
   if(!Array.isArray(value.roots)||typeof value.checkedAt!=="number")throw new Error("เซิร์ฟเวอร์ยังไม่ส่งข้อมูลความคืบหน้า");
   if(mounted.current&&request===revision.current){hasSnapshot.current=true;failures.current=0;setSnapshot(value);setReceivedAt(Date.now());setError("");}
  }catch(e){if(mounted.current&&request===revision.current){failures.current++;if(!hasSnapshot.current||failures.current>=2||/sign in|unauthenticated|http 401|session.*expired/i.test(errorMessage(e)))setError(errorMessage(e));}}
  finally{inFlight.current=false;}
 },[]);
 useEffect(()=>{
  mounted.current=true;let timer:ReturnType<typeof setTimeout>;let active=true;
  const poll=async()=>{await load();if(active)timer=setTimeout(()=>void poll(),failures.current?Math.min(10000,2500*2**Math.min(failures.current,2)):2500);};
  const visible=()=>{if(document.visibilityState==="visible")void load();};
  const freshness=setInterval(()=>setNow(Date.now()),1000);
  void poll();document.addEventListener("visibilitychange",visible);
  return()=>{active=false;mounted.current=false;revision.current++;clearTimeout(timer);clearInterval(freshness);document.removeEventListener("visibilitychange",visible);};
 },[load]);
 const [worker,setWorker]=useState<WorkerStatus|null>(()=>readCached<WorkerStatus>("/v1/admin/import-worker")?.data??null);
 useEffect(()=>{
  let disposed=false;
  let timer:ReturnType<typeof setTimeout>;
  const status=async()=>{
   if(document.visibilityState!=="hidden"){
    try{
     const value=await remote<WorkerStatus>("GET","/v1/admin/import-worker");
     if(!disposed&&typeof value.queuedPages==="number")setWorker(value);
    }catch{}
   }
   if(!disposed)timer=setTimeout(()=>void status(),15000);
  };
  void status();
  return()=>{disposed=true;clearTimeout(timer);};
 },[]);
 return <>
  <ImportProgressView snapshot={snapshot} error={error} receivedAt={receivedAt} stale={receivedAt>0&&now-receivedAt>30000} refresh={()=>void load()}/>
  {worker&&<section className="panel import-worker-status">
   <Cloud size={20} aria-hidden="true"/><div><h3>งานนำเข้าบน VPS</h3>
   <p>{worker.reauthorizationRequired?"ต้องเชื่อม Drive ใหม่":worker.lastChecked?"ตรวจ Drive ล่าสุด "+new Date(worker.lastChecked).toLocaleTimeString("th-TH"):"กำลังรอตรวจ Drive"} · {worker.watchActive?"รับแจ้งเตือนจาก Drive":"ตรวจเป็นรอบ"}</p></div>
   <span>รอ {number(worker.queuedPages+(worker.folders.queued??0)+(worker.folders.retry??0))} · มีปัญหา {number(worker.folders.failed??0)}</span>
  </section>}
 </>;
}
