import { useEffect,useRef,useState } from "react";
import { Download, LoaderCircle, Pause } from "lucide-react";
import { call,errorMessage,isUiPreview } from "../../lib/api";
import { requireAccount } from "../../lib/account";
import type { SearchResult } from "../../lib/types";
export function PackPrepare({packId="",ids=[]}:{packId?:string;ids?:string[]}){
 const [busy,setBusy]=useState(false),[progress,setProgress]=useState(""),[error,setError]=useState("");const stop=useRef(false);
 useEffect(()=>()=>{stop.current=true;},[]);
 async function run(){if(!requireAccount(()=>void run()))return;stop.current=false;setBusy(true);setError("");let done=0,failed=0;
 async function prepare(id:string,name:string,total:number){setProgress(`${done+1} / ${total} · ${name}`);try{await call("prepare_sample",{id});}catch{failed++;}done++;}
 try{if(ids.length){for(const id of ids){if(stop.current)break;await prepare(id,"กำลังเตรียมเสียง",ids.length);}}
 else{let offset=0;while(!stop.current){const r=await call<SearchResult>("library_search",{query:{pack:packId,offset,limit:100}});if(!r.samples.length)break;for(const s of r.samples){if(stop.current)break;await prepare(s.id,s.name,r.total);}offset+=r.samples.length;if(offset>=r.total)break;}}
 setProgress(`${stop.current?"พักแล้ว · ":""}พร้อม ${done-failed} เสียง${failed?` · ไม่สำเร็จ ${failed} เสียง`:""}`);
 }catch(e){setError(errorMessage(e));}finally{setBusy(false);}}
 return <div className="pack-prepare"><button className="button secondary" disabled={busy||isUiPreview} onClick={()=>void run()}>{busy?<LoaderCircle size={15} className="spin"/>:<Download size={15}/>}เตรียม{ids.length?`${ids.length} เสียงที่เลือก`:"ทั้งแพ็ก"}เข้า DAW</button>{busy&&<button className="button secondary" onClick={()=>{stop.current=true;setProgress("กำลังพักหลังไฟล์ปัจจุบันเสร็จ");}}><Pause size={15}/>พักคิว</button>}<p role="status">{progress}</p>{error&&<p role="alert">{error}</p>}</div>;
}
