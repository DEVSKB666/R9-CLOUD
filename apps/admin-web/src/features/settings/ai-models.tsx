"use client";

import { useQuery } from "@tanstack/react-query";
import { Button } from "@/components/ui/button";
import { Field, Select } from "@/components/ui/field";
import { api } from "@/lib/api";
import { formatNumber } from "@/lib/format";
import { useAction } from "@/lib/mutate";
import type { Groups } from "./parts";

/** The assistant's jobs that can each use their own 9router model or provider. */
export type JobModel = "answerModel" | "plannerModel" | "verifierModel" | "searchModel" | "fetchModel" | "imageModel";

/** What 9router offers for the jobs, and what does each one now. */
interface Jobs {
  offers: { search: string[]; fetch: string[]; image: string[] };
  using: Record<JobModel, string | null>;
}

const JOBS: { key: JobModel; label: string; hint: string; from: "models" | keyof Jobs["offers"]; canBeOff?: boolean; test?: "search" | "read" }[] = [
  { key: "answerModel", label: "ตอบคำถาม", hint: "อัตโนมัติ = ตัวที่เก่งที่สุดที่ต่อไว้และตอบได้จริง เรียงจาก Claude, GPT, Gemini แล้วใช้โมเดลหลักเป็นตัวสำรอง", from: "models" },
  { key: "plannerModel", label: "วางแผนว่าจะค้นอะไร", hint: "อัตโนมัติ = ตัวเดียวกับที่ตอบคำถาม", from: "models" },
  { key: "verifierModel", label: "ตรวจคำตอบซ้ำ", hint: "อัตโนมัติ = เลือกโมเดลคนละค่ายกับตัวที่ตอบ จะจับข้อผิดพลาดได้ดีกว่า", from: "models", canBeOff: true },
  { key: "searchModel", label: "ค้นเว็บ", hint: "อัตโนมัติ = เริ่มจากตัวที่ดีที่สุดที่ต่อไว้ ถ้าล่มจะสลับไปตัวถัดไปเอง", from: "search", test: "search" },
  { key: "fetchModel", label: "อ่านหน้าเว็บ", hint: "อัตโนมัติ = เซิร์ฟเวอร์อ่านเอง ถ้าอ่านไม่ได้จึงใช้ผู้ให้บริการใน 9router", from: "fetch", test: "read" },
  { key: "imageModel", label: "สร้างรูป", hint: "อัตโนมัติ = โมเดลสร้างรูปที่ดีที่สุดที่ต่อไว้ ปิด = ปุ่มสร้างรูปไม่ขึ้นในแอป", from: "image", canBeOff: true },
];

/** The server's own ways of doing a job, in words. */
const OWN: Record<string, string> = { wikipedia: "Wikipedia (ยังไม่มีผู้ให้บริการค้นเว็บใน 9router)", direct: "เซิร์ฟเวอร์อ่านเอง" };
const OFF = "none";

export function JobModels({ value, onChange, editable }: { value: Groups["ai"]; onChange: (patch: Partial<Groups["ai"]>) => void; editable: boolean }) {
  const jobs = useQuery({ queryKey: ["ai", "jobs"], queryFn: () => api<Jobs>("v1/admin/ai/jobs"), enabled: editable });
  const models = useQuery({ queryKey: ["ai", "models"], queryFn: () => api<{ models: string[] }>("v1/admin/ai/models"), enabled: editable, staleTime: 5 * 60_000 });
  const test = useAction((job: "search" | "read") => api<{ job: string; by: string; found: number; ms: number }>("v1/admin/ai/jobs/test", { method: "POST", body: { job } }), {
    success: (r) => `${OWN[r.by] ?? r.by} ${r.job === "search" ? `พบ ${formatNumber(r.found)} หน้า` : `อ่านได้ ${formatNumber(r.found)} ตัวอักษร`} ใน ${(r.ms / 1000).toFixed(1)} วินาที`,
  });

  return (
    <div className="grid gap-4 rounded-[10px] border border-border p-3">
      <div>
        <h4 className="text-[13px] font-semibold">โมเดลของผู้ช่วยแยกตามงาน</h4>
        <p className="mt-0.5 text-[12px] text-muted">ปล่อยเป็นอัตโนมัติได้เลย ระบบเลือกจากสิ่งที่ต่อไว้ใน 9router เช่น Claude, GPT หรือ Gemini และสลับตัวให้เองเมื่อตัวใดตัวหนึ่งล่ม</p>
        {jobs.error ? <p className="mt-1 text-[12px] text-destructive" role="alert">โหลดรายการจาก 9router ไม่ได้: {jobs.error.message}</p> : null}
      </div>
      {JOBS.map((job) => {
        const set = value[job.key] ?? "";
        const offered = (job.from === "models" ? models.data?.models : jobs.data?.offers[job.from]) ?? [];
        const now = jobs.data?.using[job.key];
        return (
          <div key={job.key} className="flex flex-wrap items-start gap-2">
            <Field label={job.label} htmlFor={`ai-${job.key}`} hint={job.hint} className="min-w-56 flex-1">
              <Select id={`ai-${job.key}`} value={set} onChange={(e) => onChange({ [job.key]: e.target.value } as Partial<Groups["ai"]>)}>
                <option value="">อัตโนมัติ</option>
                {job.canBeOff ? <option value={OFF}>ปิด</option> : null}
                {/* Chosen before, not offered now: it stays visible instead of silently changing. */}
                {set && set !== OFF && !offered.includes(set) ? <option value={set}>{set} (ไม่อยู่ในรายการของ 9router ตอนนี้)</option> : null}
                {offered.map((name) => (
                  <option key={name} value={name}>
                    {name}
                  </option>
                ))}
              </Select>
              {jobs.data ? <p className="text-[12px]">ใช้อยู่ตอนนี้: {now ? (OWN[now] ?? now) : "ไม่ได้ใช้"}</p> : null}
            </Field>
            {job.test ? (
              <Button className="sm:mt-6" loading={test.isPending && test.variables === job.test} onClick={() => test.mutate(job.test!)}>
                ทดสอบ
              </Button>
            ) : null}
          </div>
        );
      })}
    </div>
  );
}
