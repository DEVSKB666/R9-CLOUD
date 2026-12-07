"use client";

import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Field, Input, Select } from "@/components/ui/field";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { api } from "@/lib/api";
import { useAction } from "@/lib/mutate";
import { genreKeys } from "./genre-picker";

const aiKeys = { status: ["ai", "status"] as const, models: ["ai", "models"] as const };

/** 9router on the server: key (sealed, never shown again) and the model, chosen from its list. */
export function AiPanel({ canConfigure }: { canConfigure: boolean }) {
  const status = useQuery({ queryKey: aiKeys.status, queryFn: () => api<{ configured: boolean; model: string }>("v1/admin/ai") });
  const models = useQuery({
    queryKey: aiKeys.models,
    queryFn: () => api<{ models: string[] }>("v1/admin/ai/models"),
    enabled: canConfigure && !!status.data?.configured,
    staleTime: 5 * 60_000,
  });
  const [apiKey, setApiKey] = useState("");
  const [model, setModel] = useState("");
  const saveKey = useAction((key: string) => api<{ configured: boolean }>("v1/admin/ai/key", { method: "PUT", body: { apiKey: key } }), {
    success: (r) => (r.configured ? "เชื่อมต่อ 9router แล้ว เลือกโมเดลต่อได้เลย" : "ลบ key แล้ว"),
    invalidate: [aiKeys.status, aiKeys.models, genreKeys.packs],
  });
  const saveModel = useAction((m: string) => api("v1/admin/ai/model", { method: "PUT", body: { model: m } }), {
    success: "บันทึกโมเดลแล้ว ระบบจะเริ่มหาแนวให้แพ็กที่ยังไม่มีแนว",
    invalidate: [aiKeys.status, genreKeys.packs],
  });
  const test = useAction(() => api<{ model: string; ms: number }>("v1/admin/ai/test", { method: "POST" }), {
    success: (r) => `${r.model} ตอบกลับใน ${(r.ms / 1000).toFixed(1)} วินาที`,
  });
  const configured = !!status.data?.configured;
  const current = status.data?.model ?? "";
  const chosen = model || current;

  return (
    <Panel>
      <PanelHeader
        title="AI หาแนวเพลง (9router)"
        description="แพ็กที่ชื่อไม่บอกแนว ระบบจะถาม AI จากชื่อแพ็กและชื่อเสียง ใช้เฉพาะแนวที่มีในระบบ ถ้า AI ไม่แน่ใจจะรอให้เลือกเอง"
      />
      <div className="grid gap-4 p-4 text-[13px]">
        <div className="flex flex-wrap items-center gap-2">
          {configured ? <Badge tone="success">เชื่อมต่อแล้ว</Badge> : <Badge tone="warning">ยังไม่ได้ใส่ key</Badge>}
          {current ? <Badge>{current}</Badge> : configured ? <Badge tone="warning">ยังไม่ได้เลือกโมเดล</Badge> : null}
        </div>
        {canConfigure ? (
          <>
            <form
              className="flex flex-wrap items-end gap-2"
              onSubmit={(e) => {
                e.preventDefault();
                if (apiKey.trim()) saveKey.mutate(apiKey.trim(), { onSuccess: () => setApiKey("") });
              }}
            >
              <Field label={configured ? "เปลี่ยน API key" : "API key จาก dashboard ของ 9router"} htmlFor="ai-key" className="min-w-64 flex-1">
                <Input id="ai-key" type="password" autoComplete="off" value={apiKey} onChange={(e) => setApiKey(e.target.value)} placeholder="วาง key ที่นี่" />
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
          </>
        ) : (
          <p className="text-muted">ต้องมีสิทธิ์ตั้งค่าระบบจึงจะใส่ key หรือเปลี่ยนโมเดลได้</p>
        )}
      </div>
    </Panel>
  );
}
