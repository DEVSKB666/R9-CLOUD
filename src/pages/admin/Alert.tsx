import { AlertTriangle, CheckCircle2, Info } from "lucide-react";
import type { ReactNode } from "react";
export function Alert({title,children,tone="info"}:{title:string;children?:ReactNode;tone?:"info"|"error"|"success"}){
 const Icon=tone==="error"?AlertTriangle:tone==="success"?CheckCircle2:Info;
 return <div className={`workspace-alert ${tone}`} role={tone==="error"?"alert":"status"}><Icon size={18} aria-hidden="true"/><div><strong>{title}</strong>{children&&<div>{children}</div>}</div></div>;
}
