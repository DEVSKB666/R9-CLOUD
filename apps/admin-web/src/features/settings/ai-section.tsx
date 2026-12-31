"use client";

import { useQuery } from "@tanstack/react-query";
import { Disc3, FileText, ImageIcon, Languages, MicVocal, RotateCcw, Sparkles, Tags, Undo2 } from "lucide-react";
import { useState } from "react";
import { Meter } from "@/components/charts";
import { Badge, StatusBadge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Field, Input, Select } from "@/components/ui/field";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { genreKeys } from "@/features/genres/genre-picker";
import { api } from "@/lib/api";
import { formatNumber, formatRelative } from "@/lib/format";
import { useAction } from "@/lib/mutate";
import { AiCollections } from "./ai-collections";
import { Group, type Groups, Toggle } from "./parts";

export const aiKeys = { status: ["ai", "status"] as const, models: ["ai", "models"] as const, activity: ["ai", "activity"] as const };

export interface AiStatus {
  configured: boolean;
  model: string;
  callsToday: number;
  dailyLimit: number;
  /** Thumbs up and down on the assistant's answers: counts only, no words. */
  chatFeedback?: {
    days: number;
    up: number;
    down: number;
    skills: { skill: string; up: number; down: number }[];
    checked: Record<string, number>;
  };
}

/** How users rated the assistant, and which skills the low ratings came from. */
function ChatFeedback({ f }: { f: NonNullable<AiStatus["chatFeedback"]> }) {
  const total = f.up + f.down;
  const cut = (f.checked.cut ?? 0) + (f.checked.fixed ?? 0);
  return (
    <div className="grid gap-2 border-t border-border px-4 py-3">
      <div className="flex flex-wrap items-center gap-2 text-[13px]">
        <span className="font-medium">คะแนนผู้ช่วย {f.days} วันล่าสุด</span>
        {total ? (
          <>
            <Badge>ชอบ {formatNumber(f.up)}</Badge>
            <Badge>ไม่ชอบ {formatNumber(f.down)}</Badge>
            <span className="text-muted">{Math.round((f.up / total) * 100)}% ชอบ</span>
          </>
        ) : (
          <span className="text-muted">ยังไม่มีใครให้คะแนน</span>
        )}
        {cut ? <span className="text-muted">ระบบตรวจตัดหรือแก้ข้อมูลที่ไม่มีหลักฐาน {formatNumber(cut)} คำตอบ</span> : null}
      </div>
      {f.skills.length ? (
        <ul className="flex flex-wrap gap-1.5 text-[12px] text-muted">
          {f.skills.slice(0, 8).map((s) => (
            <li key={s.skill} className="rounded-md border border-border px-2 py-0.5">
              {s.skill} · {s.up}/{s.up + s.down}
            </li>
          ))}
        </ul>
      ) : null}
    </div>
  );
}

/** The jobs that can each use their own 9router model. */
type JobModel = "plannerModel" | "verifierModel" | "searchModel" | "fetchModel" | "imageModel";
const JOB_MODELS: { key: JobModel; label: string; hint: string; placeholder: string }[] = [
  { key: "plannerModel", label: "วางแผนว่าจะใช้เครื่องมืออะไร", hint: "โมเดลที่คิดเก่ง เช่น Claude หรือ GPT รุ่นใหญ่", placeholder: "เว้นว่าง = ใช้โมเดลหลัก" },
  { key: "verifierModel", label: "ตรวจคำตอบซ้ำกับแหล่งข้อมูล", hint: "ใช้คนละตัวกับโมเดลหลักจะจับข้อผิดพลาดได้ดีกว่า เช่น Gemini", placeholder: "เว้นว่าง = ไม่ตรวจซ้ำ" },
  { key: "searchModel", label: "ค้นเว็บ", hint: "ผู้ให้บริการค้นเว็บใน 9router เช่น tavily, exa, brave-search, perplexity หรือ gemini", placeholder: "เว้นว่าง = ใช้โมเดลหลัก" },
  { key: "fetchModel", label: "อ่านหน้าเว็บ", hint: "ผู้ให้บริการอ่านหน้าเว็บใน 9router เช่น jina-reader, firecrawl หรือ tavily", placeholder: "เช่น jina-reader" },
  { key: "imageModel", label: "สร้างรูป", hint: "โมเดลสร้างรูปใน 9router เช่น ของ OpenAI หรือ Gemini ถ้าเว้นว่างปุ่มสร้างรูปจะไม่ขึ้น", placeholder: "เว้นว่าง = ปิดการสร้างรูป" },
];

/** The jobs the AI does, in the words a team member would use. */
const TASKS: { key: keyof Omit<Groups["ai"], "model" | "dailyLimit" | JobModel>; label: string; description: string }[] = [
  { key: "genre", label: "หาแนวเพลงของแพ็ก", description: "แพ็กที่ชื่อไม่บอกแนว AI ดูชื่อแพ็กและชื่อเสียงแล้วเลือกจากแนวที่มีในระบบ" },
  { key: "covers", label: "เลือกปกแพ็ก", description: "AI เลือกรูปปกจริงจาก Google Drive, ไฟล์ ZIP และผลค้นเว็บ พร้อมคิดคำค้นให้แม่นขึ้น" },
  { key: "sounds", label: "จัดหมวดเสียงที่ยังเป็น Other", description: "เติมเครื่องดนตรี ชนิดเสียง และแนว ให้เสียงที่ระบบแยกเองไม่ได้" },
  { key: "descriptions", label: "เขียนคำอธิบายและแท็กของแพ็ก", description: "ร่างคำอธิบายสั้นและแท็กให้แพ็กที่ยังว่าง ผู้ใช้เห็นในแอป แก้ทับได้เสมอ" },
  { key: "artists", label: "หาศิลปินของแพ็ก", description: "อ่านชื่อศิลปินจากชื่อแพ็ก ผูกกับหน้าศิลปิน หรือสร้างหน้าร่างให้ตรวจก่อนเผยแพร่" },
  { key: "search", label: "ค้นหาด้วยภาษาธรรมดาในแอป", description: "ผู้ใช้พิมพ์ประโยคธรรมดา AI แปลงเป็นตัวกรองแนว ชนิด BPM และคีย์" },
  { key: "chat", label: "ผู้ช่วยแชตในแอป", description: "ผู้ใช้ถามได้ทุกเรื่อง ผู้ช่วยตอบภาษาไทยเสมอ ตัวเลขทุกตัวต้องมาจากคลังเสียง Deezer เว็บ การวัดเสียงในเครื่อง หรือการคำนวณ ข้อมูลที่ไม่มีหลักฐานถูกตัดออก สิ่งที่เปลี่ยนข้อมูลผู้ใช้ต้องกดยืนยัน ลบอะไรไม่ได้ คนละไม่เกิน 60 คำถามต่อวัน คำถามหนึ่งใช้การเรียก AI 2-6 ครั้ง" },
  { key: "webSearch", label: "ผู้ช่วยค้นเว็บและอ่านหน้าเว็บ", description: "ให้ผู้ช่วยค้นข้อมูลทั่วโลกผ่าน 9router แล้วอ่านหน้าเว็บจริงเพื่อยืนยัน ทุกคำตอบแสดงแหล่งที่มา คนละไม่เกิน 20 ครั้งต่อนาที" },
  { key: "images", label: "ผู้ช่วยสร้างรูป", description: "ผู้ใช้กดยืนยันก่อนทุกครั้ง ต้องเลือกโมเดลสร้างรูปด้านล่าง คนละไม่เกิน 3 รูปต่อนาที" },
  { key: "collections", label: "ร่างคอลเลกชันประจำสัปดาห์", description: "ทุกวันจันทร์ AI จัดชุดเสียงตามธีมให้ทีมตรวจ เผยแพร่เมื่อทีมกดเท่านั้น" },
  { key: "digest", label: "สรุปประจำวันทาง Discord", description: "ทุกเช้า 8 โมง ส่งสรุปผู้ใช้ใหม่ การฟัง งานของ AI และสิ่งที่ต้องจัดการ" },
];

function Connection({ editable }: { editable: boolean }) {
  const status = useQuery({ queryKey: aiKeys.status, queryFn: () => api<AiStatus>("v1/admin/ai") });
  const models = useQuery({ queryKey: aiKeys.models, queryFn: () => api<{ models: string[] }>("v1/admin/ai/models"), enabled: editable && !!status.data?.configured, staleTime: 5 * 60_000 });
  const [apiKey, setApiKey] = useState("");
  const [model, setModel] = useState("");
  const saveKey = useAction((key: string) => api<{ configured: boolean }>("v1/admin/ai/key", { method: "PUT", body: { apiKey: key } }), {
    success: (r) => (r.configured ? "เชื่อมต่อ 9router แล้ว เลือกโมเดลต่อได้เลย" : "ลบ key แล้ว"),
    invalidate: [aiKeys.status, aiKeys.models, genreKeys.packs],
  });
  const saveModel = useAction((m: string) => api("v1/admin/ai/model", { method: "PUT", body: { model: m } }), { success: "บันทึกโมเดลแล้ว AI เริ่มทำงานกับงานที่รออยู่", invalidate: [aiKeys.status, genreKeys.packs] });
  const test = useAction(() => api<{ model: string; ms: number }>("v1/admin/ai/test", { method: "POST" }), { success: (r) => `${r.model} ตอบกลับใน ${(r.ms / 1000).toFixed(1)} วินาที` });
  const d = status.data;
  const configured = !!d?.configured;
  const current = d?.model ?? "";
  const chosen = model || current;
  const state = !configured ? <StatusBadge tone="warning" label="ยังไม่ได้ใส่ key" /> : !current ? <StatusBadge tone="warning" label="ยังไม่ได้เลือกโมเดล" /> : <StatusBadge tone="success" label="พร้อมทำงาน" />;

  return (
    <Panel>
      <div className="flex items-start gap-3 p-4">
        <span className="grid size-10 shrink-0 place-items-center rounded-[10px] bg-primary-soft text-primary">
          <Sparkles className="size-5" />
        </span>
        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-center gap-2">
            <h3 className="text-[15px] font-semibold">9router บนเซิร์ฟเวอร์</h3>
            {d ? state : null}
            {current ? <Badge>{current}</Badge> : null}
          </div>
          <p className="mt-0.5 text-[13px] text-muted">AI ทั้งระบบใช้ตัวนี้ key เข้ารหัสเก็บบนเซิร์ฟเวอร์ ไม่ส่งไปที่ browser หรือแอปผู้ใช้</p>
        </div>
      </div>
      {d ? (
        <div className="border-t border-border px-4 py-3">
          <Meter label="การเรียก AI วันนี้" used={d.callsToday} total={Math.max(d.dailyLimit, 1)} format={(v) => formatNumber(v)} warnAt={0.8} critAt={0.98} />
        </div>
      ) : null}
      {d?.chatFeedback ? <ChatFeedback f={d.chatFeedback} /> : null}
      {editable ? (
        <div className="grid gap-4 border-t border-border p-4">
          <form
            className="flex flex-wrap items-end gap-2"
            onSubmit={(e) => {
              e.preventDefault();
              if (apiKey.trim()) saveKey.mutate(apiKey.trim(), { onSuccess: () => setApiKey("") });
            }}
          >
            <Field label={configured ? "เปลี่ยน API key" : "API key จาก dashboard ของ 9router"} htmlFor="ai-key" className="min-w-64 flex-1">
              <Input id="ai-key" type="password" autoComplete="off" value={apiKey} onChange={(e) => setApiKey(e.target.value)} placeholder={configured ? "ตั้งไว้แล้ว วางใหม่เพื่อเปลี่ยน" : "วาง key ที่นี่"} />
            </Field>
            <Button type="submit" variant="primary" loading={saveKey.isPending} disabled={!apiKey.trim()}>
              บันทึก key
            </Button>
            {configured ? (
              <Button variant="ghost" onClick={() => saveKey.mutate("")} loading={saveKey.isPending}>
                ลบ key
              </Button>
            ) : null}
          </form>
          {configured ? (
            <div className="flex flex-wrap items-end gap-2">
              <Field label="โมเดล" htmlFor="ai-model" className="min-w-64 flex-1">
                <Select id="ai-model" value={chosen} onChange={(e) => setModel(e.target.value)} disabled={!models.data}>
                  <option value="">{models.isPending ? "กำลังโหลดรายการโมเดล" : models.error ? "โหลดรายการโมเดลไม่ได้" : "เลือกโมเดล"}</option>
                  {models.data?.models.map((m) => (
                    <option key={m} value={m}>
                      {m}
                    </option>
                  ))}
                </Select>
              </Field>
              <Button variant="primary" loading={saveModel.isPending} disabled={!chosen || chosen === current} onClick={() => saveModel.mutate(chosen)}>
                บันทึกโมเดล
              </Button>
              <Button variant="ghost" loading={test.isPending} disabled={!current} onClick={() => test.mutate()}>
                ทดสอบ
              </Button>
            </div>
          ) : null}
          {models.error ? <p className="text-[12px] text-destructive">{models.error.message}</p> : null}
        </div>
      ) : null}
    </Panel>
  );
}

type ActivityField = "genreLookup" | "aiDescribe" | "aiThai" | "aiArtist" | "aiSound" | "aiCover";

interface ActivityItem {
  logicalKey: string;
  field: ActivityField;
  title: string;
  detail: string;
  reason?: string | null;
  tags?: string[] | null;
  at: number;
}

interface Activity {
  items: ActivityItem[];
  counts: Partial<Record<ActivityField, number>>;
  callsToday: number;
  dailyLimit: number;
}

/** What each kind of AI result is, for people reading the list. */
const KINDS: Record<ActivityField, { label: string; icon: typeof Sparkles }> = {
  genreLookup: { label: "แนวเพลง", icon: Disc3 },
  aiCover: { label: "ปกแพ็ก", icon: ImageIcon },
  aiSound: { label: "หมวดเสียง", icon: Tags },
  aiDescribe: { label: "คำอธิบาย", icon: FileText },
  aiThai: { label: "แปลไทย", icon: Languages },
  aiArtist: { label: "ศิลปิน", icon: MicVocal },
};

function AiActivity({ editable }: { editable: boolean }) {
  const [kind, setKind] = useState<ActivityField | "all">("all");
  const activity = useQuery({ queryKey: aiKeys.activity, queryFn: () => api<Activity>("v1/admin/ai/activity") });
  const body = (item: ActivityItem) => ({ logicalKey: item.logicalKey, field: item.field });
  const undo = useAction((item: ActivityItem) => api("v1/admin/ai/activity/undo", { method: "POST", body: body(item) }), { success: "ยกเลิกผลนี้แล้ว", invalidate: [["ai"]] });
  const redo = useAction((item: ActivityItem) => api("v1/admin/ai/activity/redo", { method: "POST", body: body(item) }), { success: "ส่งให้ AI ทำใหม่แล้ว", invalidate: [["ai"]] });
  const d = activity.data;
  const items = (d?.items ?? []).filter((i) => kind === "all" || i.field === kind);
  const fields = Object.keys(KINDS) as ActivityField[];

  return (
    <Panel>
      <PanelHeader title="สิ่งที่ AI ทำ" description="ผลล่าสุดของ AI อัปเดตเองเมื่อมีงานใหม่ ยกเลิกผลไหนได้ทันที ค่าเดิมกลับมาเหมือนก่อน AI แก้" />
      <div className="grid grid-cols-2 gap-px border-b border-border bg-border sm:grid-cols-3 lg:grid-cols-6">
        {fields.map((f) => {
          const Icon = KINDS[f].icon;
          const active = kind === f;
          return (
            <button
              key={f}
              type="button"
              onClick={() => setKind(active ? "all" : f)}
              aria-pressed={active}
              className={`flex items-center gap-3 bg-surface px-4 py-3 text-left transition-colors hover:bg-primary-soft/50 focus-visible:outline-2 focus-visible:outline-ring ${active ? "bg-primary-soft/70" : ""}`}
            >
              <Icon className={`size-4 shrink-0 ${active ? "text-primary" : "text-muted"}`} />
              <span className="min-w-0">
                <span className="block text-[18px] font-semibold tabular-nums leading-tight">{formatNumber(d?.counts[f] ?? 0)}</span>
                <span className="block truncate text-[12px] text-muted">{KINDS[f].label}</span>
              </span>
            </button>
          );
        })}
      </div>
      {activity.isPending ? (
        <p className="p-4 text-[13px] text-muted">กำลังโหลด</p>
      ) : items.length === 0 ? (
        <p className="p-6 text-center text-[13px] text-muted">{kind === "all" ? "AI ยังไม่ได้ทำอะไร ใส่ key และเลือกโมเดลด้านบน แล้วงานที่เปิดไว้จะเริ่มเอง" : `ยังไม่มีผล${KINDS[kind].label}จาก AI`}</p>
      ) : (
        <ul className="max-h-[520px] divide-y divide-border overflow-y-auto">
          {items.map((item) => {
            const Icon = KINDS[item.field].icon;
            return (
              <li key={`${item.field}:${item.logicalKey}`} className="group flex items-start gap-3 px-4 py-3">
                <span className="mt-0.5 grid size-7 shrink-0 place-items-center rounded-[8px] bg-primary-soft text-primary">
                  <Icon className="size-3.5" />
                </span>
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-baseline gap-x-2">
                    <span className="truncate text-[13px] font-medium">{item.title || item.logicalKey}</span>
                    <span className="text-[12px] text-muted">{KINDS[item.field].label}</span>
                    <span className="text-[12px] text-muted tabular-nums">{formatRelative(item.at)}</span>
                  </div>
                  <p className="mt-0.5 line-clamp-2 text-[13px]">{item.detail}</p>
                  {item.tags?.length ? (
                    <div className="mt-1.5 flex flex-wrap gap-1">
                      {item.tags.map((t) => (
                        <Badge key={t}>{t}</Badge>
                      ))}
                    </div>
                  ) : null}
                  {item.reason ? <p className="mt-0.5 text-[12px] text-muted">{item.reason}</p> : null}
                </div>
                {editable ? (
                  <div className="flex shrink-0 gap-1">
                    <Button size="sm" variant="ghost" title="ให้ AI ทำรายการนี้ใหม่" loading={redo.isPending && redo.variables === item} onClick={() => redo.mutate(item)}>
                      <RotateCcw className="size-3.5" />
                      ทำใหม่
                    </Button>
                    <Button size="sm" variant="ghost" title="เอาผลของ AI ออก" loading={undo.isPending && undo.variables === item} onClick={() => undo.mutate(item)}>
                      <Undo2 className="size-3.5" />
                      ยกเลิก
                    </Button>
                  </div>
                ) : null}
              </li>
            );
          })}
        </ul>
      )}
    </Panel>
  );
}

export function AiSection({ value, editable, canEditCatalog }: { value: Groups["ai"]; editable: boolean; canEditCatalog: boolean }) {
  return (
    <div className="grid gap-6">
      <Connection editable={editable} />
      <Group key={JSON.stringify(value)} name="ai" title="งานที่ให้ AI ทำ" description="ปิดงานไหน AI จะไม่แตะส่วนนั้น ค่าที่ทีมตั้งเองไม่ถูก AI เขียนทับ" value={value} editable={editable}>
        {(d, set) => (
          <>
            {TASKS.map((t) => (
              <Toggle key={t.key} id={`ai-${t.key}`} label={t.label} description={t.description} checked={d[t.key]} onChange={(v) => set({ [t.key]: v } as Partial<Groups["ai"]>)} />
            ))}
            <Field label="เรียก AI ได้สูงสุดต่อวัน" htmlFor="ai-limit" hint="นับทุกงานรวมกัน 0 = หยุด AI ทั้งหมดชั่วคราว">
              <Input id="ai-limit" type="number" min={0} max={20000} value={d.dailyLimit} onChange={(e) => set({ dailyLimit: Math.max(0, Math.round(Number(e.target.value))) })} className="w-32" />
            </Field>
            <div className="grid gap-3 rounded-[10px] border border-border p-3">
              <div>
                <h4 className="text-[13px] font-semibold">โมเดลของผู้ช่วยแยกตามงาน</h4>
                <p className="mt-0.5 text-[12px] text-muted">ใส่ชื่อโมเดลหรือผู้ให้บริการตามที่ 9router ใช้ งานที่เว้นว่างใช้โมเดลหลักด้านบน</p>
              </div>
              {JOB_MODELS.map((m) => (
                <Field key={m.key} label={m.label} htmlFor={`ai-${m.key}`} hint={m.hint}>
                  <Input id={`ai-${m.key}`} value={d[m.key] ?? ""} placeholder={m.placeholder} autoComplete="off" spellCheck={false}
                    onChange={(e) => set({ [m.key]: e.target.value.replace(/[^A-Za-z0-9\-_./:@]/g, "").slice(0, 200) } as Partial<Groups["ai"]>)} />
                </Field>
              ))}
            </div>
          </>
        )}
      </Group>
      <AiCollections editable={canEditCatalog} canSendDigest={editable} />
      <AiActivity editable={canEditCatalog} />
    </div>
  );
}
