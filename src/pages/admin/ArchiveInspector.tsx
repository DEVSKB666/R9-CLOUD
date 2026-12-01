import { useCallback, useEffect, useMemo, useState, useRef } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import {
  AlertTriangle,
  Check,
  ChevronDown,
  File,
  FileArchive,
  FileText,
  Folder,
  Image,
  Loader2,
  Music2,
  RefreshCw,
  RotateCcw,
  Search,
  SlidersHorizontal,
  X,
} from "lucide-react";
import { bytes, errorMessage, remote } from "../../lib/api";

interface ArchiveInfo {
  id: string;
  name: string;
  path: string;
  size: number;
  modifiedTime: string;
  state: string;
  attempts: number;
  error: string;
  reason: string;
  extractionState: string | null;
  extractionError: string | null;
  imported: number;
  sampleEntries: string[];
}
interface ArchivesData {
  rootId: string;
  archives: ArchiveInfo[];
  summary: { total: number; ready: number; problems: number; sounds: number };
}
interface ArchiveItem {
  path: string;
  bytes: number;
  directory: boolean;
  kind: string;
  status: string;
  reason: string;
  imported: boolean;
}
interface ContentsData {
  items: ArchiveItem[];
  summary: { total: number; ready: number; skipped: number; imported: number };
}
const stateLabel: Record<string, string> = {
  complete: "นำเข้าแล้ว",
  retry: "ติดขัด · กำลังลองใหม่",
  queued: "รอคิว",
  running: "กำลังอ่าน",
  cancelled: "ยกเลิก",
  paused: "หยุดชั่วคราว",
  "not-started": "ยังไม่เริ่ม",
};
function stateKey(state: string) {
  if (state === "complete") return "ok";
  if (state === "queued" || state === "running") return "busy";
  if (state === "not-started" || state === "cancelled") return "idle";
  return "bad";
}
function KindIcon({ kind, directory }: { kind: string; directory: boolean }) {
  if (directory || kind === "folder") return <Folder size={14} />;
  if (kind === "audio") return <Music2 size={14} />;
  if (kind === "preset") return <SlidersHorizontal size={14} />;
  if (kind === "image") return <Image size={14} />;
  if (kind === "document") return <FileText size={14} />;
  return <File size={14} />;
}
export function ArchiveInspector({
  root,
  onClose,
  notify,
}: {
  root: { id: string; name: string } | null;
  onClose: () => void;
  notify: (message: string, error?: boolean) => void;
}) {
  const [data, setData] = useState<ArchivesData | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  const [query, setQuery] = useState("");
  const [expanded, setExpanded] = useState<string | null>(null);
  const [contents, setContents] = useState<Record<string, ContentsData>>({});
  const [contentsBusy, setContentsBusy] = useState<string | null>(null);
  const [retrying, setRetrying] = useState<string | null>(null);
  const revision = useRef(0);
  const load = useCallback(async () => {
    if (!root) return;
    const rev=++revision.current;
    setLoading(true);
    try {
      const capabilities=await remote<{capabilities?:string[]}>("GET","/v1/capabilities");
      if(capabilities.capabilities && !capabilities.capabilities.includes("archive-inspector")) throw new Error("backend รุ่นนี้ยังไม่รองรับการดู ZIP กรุณาอัปเดต backend");
      const d = await remote<ArchivesData>(
        "GET",
        `/v1/admin/sources/${encodeURIComponent(root.id)}/archives`,
      );
      if(rev!==revision.current)return;
      setData(d);
      setError("");
    } catch (e) {
      if(rev!==revision.current)return;
      const message=errorMessage(e);
      setError(message.includes("404")?"บริการดู ZIP ยังไม่พร้อมหรือแหล่งเสียงนี้ถูกนำออกแล้ว กรุณาอัปเดต backend แล้วรีเฟรช":message);
    } finally {
      if(rev===revision.current)setLoading(false);
    }
  }, [root]);
  useEffect(() => {
    if (!root) return;
    setData(null);setContents({});setExpanded(null);setError("");setQuery("");setContentsBusy(null);setRetrying(null);
    void load();
    const timer = setInterval(() => void load(), 12000);
    return () => {clearInterval(timer);revision.current++;};
  }, [root, load]);
  const filtered = useMemo(
    () =>
      (data?.archives ?? []).filter(
        (a) =>
          !query ||
          a.name.toLowerCase().includes(query.toLowerCase()) ||
          a.path.toLowerCase().includes(query.toLowerCase()),
      ),
    [data, query],
  );
  async function toggle(file: string) {
    if (expanded === file) {
      setExpanded(null);
      return;
    }
    setExpanded(file);
    if (contents[file] || !root) return;
    setContentsBusy(file);
    try {
      const d = await remote<ContentsData>(
        "GET",
        `/v1/admin/sources/${encodeURIComponent(root.id)}/archives/${encodeURIComponent(file)}/entries`,
      );
      setContents((c) => ({ ...c, [file]: d }));
      setError("");
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setContentsBusy(null);
    }
  }
  async function retry(file: string) {
    if (!root) return;
    setRetrying(file);
    try {
      await remote(
        "POST",
        `/v1/admin/sources/${encodeURIComponent(root.id)}/archives/${encodeURIComponent(file)}/retry`,
        {},
      );
      setContents((c) => {
        const next = { ...c };
        delete next[file];
        return next;
      });
      await load();
      notify("ส่งงานนำเข้า ZIP ใหม่อีกครั้งแล้ว");
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setRetrying(null);
    }
  }
  const summary = data?.summary;
  return (
    <Dialog.Root open={root !== null} onOpenChange={(open) => !open && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className="ai-overlay" />
        <Dialog.Content className="ai-modal" aria-describedby="ai-desc">
          <div className="ai-glow" aria-hidden="true" />
          <header className="ai-head">
            <div className="ai-orb">
              <FileArchive size={23} />
            </div>
            <div className="ai-heading">
              <Dialog.Title className="ai-title">สิ่งที่อยู่ใน ZIP</Dialog.Title>
              <Dialog.Description id="ai-desc" className="ai-desc">
                ตรวจทุกแพ็กใน <strong>{root?.name}</strong> ว่ามีไฟล์อะไร อันไหนเข้าแล้ว
                และอันไหนติดขัดเพราะอะไร
              </Dialog.Description>
            </div>
            <Dialog.Close asChild>
              <button className="ai-close" aria-label="ปิด">
                <X size={16} />
              </button>
            </Dialog.Close>
          </header>
          <div className="ai-stats">
            {[
              ["ZIP ทั้งหมด", summary?.total ?? 0, "archive"],
              ["นำเข้าแล้ว", summary?.ready ?? 0, "ok"],
              ["มีปัญหา", summary?.problems ?? 0, "bad"],
              ["เสียงในคลัง", summary?.sounds ?? 0, "sound"],
            ].map(([label, value, tone], i) => (
              <div className={`ai-stat ai-stat-${tone}`} key={String(label)} style={{ animationDelay: `${i * 60}ms` }}>
                <span>{label}</span>
                <strong>{summary?Number(value).toLocaleString("th-TH"):"—"}</strong>
              </div>
            ))}
          </div>
          <div className="ai-toolbar">
            <label className="ai-search">
              <Search size={15} />
              <input
                aria-label="ค้นหา ZIP หรือไฟล์"
                placeholder="ค้นหาชื่อ ZIP หรือไฟล์ข้างใน…"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
              />
            </label>
            <button className="button secondary ai-refresh" onClick={() => void load()} disabled={loading}>
              {loading ? <Loader2 size={14} className="ai-spin" /> : <RefreshCw size={14} />}
              รีเฟรช
            </button>
          </div>
          {error && <p className="ai-error" role="alert"><AlertTriangle size={14} />{error}</p>}
          <div className="ai-body">
            {error && !data ? (<div className="ai-empty"><AlertTriangle size={30}/><strong>โหลดข้อมูล ZIP ไม่สำเร็จ</strong><p>ยังไม่สามารถยืนยันจำนวน ZIP ได้</p><button className="button secondary" onClick={()=>void load()}>ลองอีกครั้ง</button></div>) : loading && !data ? (
              <div className="ai-skeleton"><span /><span /><span /></div>
            ) : filtered.length === 0 ? (
              <div className="ai-empty">
                <FileArchive size={30} />
                <strong>{query?"ไม่พบรายการที่ตรงคำค้น":"ไม่พบ ZIP ในแหล่งเสียงนี้"}</strong>
                <p>อัปโหลดไฟล์ .zip ลงโฟลเดอร์บน Drive แล้วกด “สแกนใหม่”</p>
              </div>
            ) : (
              filtered.map((a, i) => {
                const open = expanded === a.id;
                const content = contents[a.id];
                const items = (content?.items ?? []).filter(
                  (it) => !query || it.path.toLowerCase().includes(query.toLowerCase()),
                );
                return (
                  <article className={`ai-archive ${open ? "open" : ""}`} key={a.id} style={{ animationDelay: `${Math.min(i, 8) * 50}ms` }}>
                    <button className="ai-archive-head" onClick={() => void toggle(a.id)} aria-expanded={open}>
                      <span className={`ai-file-icon ai-file-${stateKey(a.state)}`}><FileArchive size={18} /></span>
                      <span className="ai-archive-main">
                        <strong>{a.name}</strong>
                        <small>{a.path} · {bytes(a.size)}{a.modifiedTime ? ` · ${new Date(a.modifiedTime).toLocaleDateString("th-TH")}` : ""}</small>
                      </span>
                      <span className={`ai-pill ai-pill-${stateKey(a.state)}`}>{stateLabel[a.state] ?? a.state}</span>
                      <ChevronDown size={16} className="ai-chev" />
                    </button>
                    <div className="ai-meta">
                      <span><Check size={12} /> นำเข้า {a.imported} เสียง</span>
                      {a.attempts > 0 && <span><RotateCcw size={12} /> ลองมา {a.attempts} ครั้ง</span>}
                      {a.sampleEntries.length > 0 && <span className="ai-meta-files">{a.sampleEntries.join(" · ")}</span>}
                    </div>
                    {(a.reason || a.extractionError) && (
                      <p className="ai-reason"><AlertTriangle size={13} />{a.reason || a.extractionError}</p>
                    )}
                    <div className="ai-actions">
                      <button className="button secondary" onClick={() => void toggle(a.id)} disabled={contentsBusy === a.id}>
                        {contentsBusy === a.id ? <Loader2 size={13} className="ai-spin" /> : <Folder size={13} />}
                        {open ? "ซ่อนรายการ" : "ดูไฟล์ข้างใน"}
                      </button>
                      {a.state !== "complete" && (
                        <button className="button secondary" onClick={() => void retry(a.id)} disabled={retrying === a.id}>
                          {retrying === a.id ? <Loader2 size={13} className="ai-spin" /> : <RotateCcw size={13} />}
                          ลองนำเข้าใหม่
                        </button>
                      )}
                    </div>
                    {open && (
                      <div className="ai-contents">
                        {!content ? (
                          <p className="ai-loading"><Loader2 size={14} className="ai-spin" />กำลังอ่านสารบัญ ZIP จาก Drive…</p>
                        ) : (
                          <>
                            <div className="ai-contents-head">
                              <span>รายการในแพ็ก {content.summary.total.toLocaleString("th-TH")} รายการ</span>
                              <span>พร้อมนำเข้า {content.summary.ready} · ถูกข้าม {content.summary.skipped} · อยู่ในคลัง {content.summary.imported}</span>
                            </div>
                            <div className="ai-rows">
                              {items.slice(0, 300).map((it) => (
                                <div className={`ai-row ai-row-${it.status}`} key={it.path}>
                                  <span className="ai-kind"><KindIcon kind={it.kind} directory={it.directory} /></span>
                                  <span className="ai-row-path" title={it.path}>{it.path}</span>
                                  <span className="ai-row-size">{bytes(it.bytes)}</span>
                                  <span className={`ai-tag ${it.imported ? "ai-tag-in" : it.status === "ready" ? "ai-tag-ready" : "ai-tag-out"}`}>
                                    {it.imported ? "ในคลัง" : it.status === "ready" ? "พร้อม" : "ข้าม"}
                                  </span>
                                  {it.reason && <span className="ai-row-reason" title={it.reason}>{it.reason}</span>}
                                </div>
                              ))}
                              {items.length === 0 && <p className="ai-loading">ไม่มีไฟล์ตรงกับคำค้นหา</p>}
                              {items.length > 300 && <p className="ai-loading">แสดง 300 รายการแรกจาก {items.length} รายการ</p>}
                            </div>
                          </>
                        )}
                      </div>
                    )}
                  </article>
                );
              })
            )}
          </div>
          <footer className="ai-foot">
            <span>อ่านสารบัญจาก Drive โดยไม่ดาวน์โหลดทั้งแพ็ก · ไฟล์ใน Drive ไม่ถูกเปลี่ยน</span>
            <button className="button secondary" onClick={onClose}>ปิด</button>
          </footer>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
