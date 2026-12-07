"use client";

import { BrandIcon } from "@/components/brand-icon";
import { useQuery } from "@tanstack/react-query";
import { zodResolver } from "@hookform/resolvers/zod";
import { Plus } from "lucide-react";
import { useState } from "react";
import { useForm, useWatch } from "react-hook-form";
import { z } from "zod";
import { Empty, Mono, PageHeader, QueryError } from "@/components/page";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Field, Input, Select, Textarea } from "@/components/ui/field";
import { Checkbox, Dialog, DialogContent } from "@/components/ui/overlay";
import { Panel, PanelHeader, Skeleton } from "@/components/ui/panel";
import { api, newIdempotencyKey } from "@/lib/api";
import { formatDateTime, formatNumber } from "@/lib/format";
import { useAction } from "@/lib/mutate";
import { can } from "@/lib/perms";
import { keys } from "@/lib/realtime/handlers";
import { useMe } from "@/providers/app-providers";

type Plan = { id: string; name: string; description: string; currency: string; priceMinor: number; credits: number; stripePriceId: string; active: boolean };
type Order = { id: string; userId: string; email: string; kind: string; status: string; currency: string; amountMinor: number; createdAt: number };
type Subscription = { userId: string; email: string; planId: string; planName: string | null; status: string; creditsPerPeriod: number };
const CURRENCIES = ["usd", "thb", "eur", "gbp", "aud", "cad", "jpy"] as const;

function money(minor: number, currency: string) {
  const zeroDecimal = currency === "jpy";
  return new Intl.NumberFormat("th-TH", { style: "currency", currency: currency.toUpperCase() }).format(zeroDecimal ? minor : minor / 100);
}

const planSchema = z.object({
  name: z.string().trim().min(1, "ใส่ชื่อ").max(100),
  description: z.string().max(2000),
  currency: z.enum(CURRENCIES),
  price: z.coerce.number().positive("มากกว่า 0"),
  credits: z.coerce.number().int().min(1).max(100_000),
  stripePriceId: z.string().regex(/^price_/, "ต้องขึ้นต้นด้วย price_"),
  active: z.boolean(),
  reason: z.string().trim().min(8, "อย่างน้อย 8 ตัวอักษร").max(500),
});
type PlanForm = z.input<typeof planSchema>;

function PlanDialog({ plan, open, onOpenChange }: { plan: Plan | null; open: boolean; onOpenChange: (v: boolean) => void }) {
  const form = useForm<PlanForm, unknown, z.output<typeof planSchema>>({
    resolver: zodResolver(planSchema),
    values: {
      name: plan?.name ?? "",
      description: plan?.description ?? "",
      currency: (plan?.currency as (typeof CURRENCIES)[number]) ?? "usd",
      price: plan ? (plan.currency === "jpy" ? plan.priceMinor : plan.priceMinor / 100) : 0,
      credits: plan?.credits ?? 100,
      stripePriceId: plan?.stripePriceId ?? "",
      active: plan?.active ?? false,
      reason: "",
    },
  });
  const save = useAction(
    (v: z.output<typeof planSchema>) => {
      const { price, ...rest } = v;
      return api("v1/admin/plans", { method: "POST", body: { ...(plan ? { id: plan.id } : {}), ...rest, priceMinor: Math.round(v.currency === "jpy" ? price : price * 100) } });
    },
    { success: "บันทึกแพ็กเกจแล้ว", invalidate: [keys.billing] },
  );
  const e = form.formState.errors;
  const active = useWatch({ control: form.control, name: "active" });
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent title={plan ? `แก้ไข ${plan.name}` : "เพิ่มแพ็กเกจเครดิต"} wide>
        <form className="grid gap-4" onSubmit={form.handleSubmit((v) => save.mutate(v, { onSuccess: () => onOpenChange(false) }))}>
          <Field label="ชื่อ" htmlFor="pl-name" error={e.name?.message}>
            <Input id="pl-name" {...form.register("name")} />
          </Field>
          <Field label="คำอธิบาย" htmlFor="pl-desc">
            <Textarea id="pl-desc" {...form.register("description")} />
          </Field>
          <div className="grid gap-4 sm:grid-cols-3">
            <Field label="สกุลเงิน" htmlFor="pl-cur">
              <Select id="pl-cur" {...form.register("currency")}>
                {CURRENCIES.map((c) => (
                  <option key={c} value={c}>
                    {c.toUpperCase()}
                  </option>
                ))}
              </Select>
            </Field>
            <Field label="ราคา" htmlFor="pl-price" error={e.price?.message}>
              <Input id="pl-price" type="number" step="0.01" {...form.register("price")} />
            </Field>
            <Field label="เครดิต" htmlFor="pl-credits" error={e.credits?.message}>
              <Input id="pl-credits" type="number" {...form.register("credits")} />
            </Field>
          </div>
          <Field label="Stripe Price ID" htmlFor="pl-stripe" error={e.stripePriceId?.message}>
            <Input id="pl-stripe" {...form.register("stripePriceId")} />
          </Field>
          <Checkbox label="เปิดขาย" checked={!!active} onCheckedChange={(v) => form.setValue("active", v, { shouldDirty: true })} />
          <Field label="เหตุผล" htmlFor="pl-reason" error={e.reason?.message}>
            <Input id="pl-reason" {...form.register("reason")} />
          </Field>
          <div className="flex justify-end gap-2">
            <Button onClick={() => onOpenChange(false)}>ยกเลิก</Button>
            <Button type="submit" variant="primary" loading={save.isPending}>
              บันทึก
            </Button>
          </div>
        </form>
      </DialogContent>
    </Dialog>
  );
}

function CreditAdjust() {
  const [form, setForm] = useState({ userId: "", delta: "", reason: "" });
  const [key, setKey] = useState(newIdempotencyKey);
  const adjust = useAction(() => api<{ balance?: number; duplicate?: boolean }>("v1/admin/credits/adjust", { method: "POST", body: { userId: form.userId.trim(), delta: Number(form.delta), reason: form.reason.trim(), idempotencyKey: key } }), {
    success: (r) => (r.duplicate ? "รายการนี้ถูกบันทึกไปแล้ว" : `ยอดคงเหลือใหม่ ${formatNumber(r.balance)} เครดิต`),
    invalidate: [keys.accounts, keys.billing],
  });
  const delta = Number(form.delta);
  const ok = /^[0-9a-f-]{36}$/i.test(form.userId.trim()) && Number.isInteger(delta) && delta !== 0 && Math.abs(delta) <= 1_000_000 && form.reason.trim().length >= 8;
  return (
    <Panel>
      <PanelHeader title="ปรับเครดิต" description="บวกหรือลบเครดิตของผู้ใช้ ยอดติดลบไม่ได้ กดซ้ำจะไม่ถูกบันทึกซ้ำ" />
      <form
        className="grid gap-4 p-4 sm:grid-cols-[2fr_1fr_2fr_auto] sm:items-end"
        onSubmit={(e) => {
          e.preventDefault();
          if (ok)
            adjust.mutate(undefined, {
              onSuccess: () => {
                setForm({ userId: "", delta: "", reason: "" });
                setKey(newIdempotencyKey());
              },
            });
        }}
      >
        <Field label="User ID" htmlFor="ca-user">
          <Input id="ca-user" value={form.userId} onChange={(e) => setForm({ ...form, userId: e.target.value })} />
        </Field>
        <Field label="จำนวน (+/-)" htmlFor="ca-delta">
          <Input id="ca-delta" type="number" value={form.delta} onChange={(e) => setForm({ ...form, delta: e.target.value })} />
        </Field>
        <Field label="เหตุผล" htmlFor="ca-reason">
          <Input id="ca-reason" value={form.reason} onChange={(e) => setForm({ ...form, reason: e.target.value })} />
        </Field>
        <Button type="submit" variant="primary" disabled={!ok} loading={adjust.isPending}>
          ปรับเครดิต
        </Button>
      </form>
    </Panel>
  );
}

export default function BillingPage() {
  const me = useMe();
  const [editing, setEditing] = useState<Plan | null | undefined>(undefined);
  const manage = can(me, "billing.manage");
  const plans = useQuery({ queryKey: [...keys.billing, "plans"], queryFn: () => api<{ plans: Plan[] }>("v1/admin/plans") });
  const orders = useQuery({ queryKey: [...keys.billing, "orders"], queryFn: () => api<{ orders: Order[] }>("v1/admin/orders"), enabled: manage });
  const subs = useQuery({ queryKey: [...keys.billing, "subscriptions"], queryFn: () => api<{ subscriptions: Subscription[] }>("v1/admin/subscriptions"), enabled: manage && !!me?.billingEnabled });

  if (me && !me.billingEnabled)
    return (
      <>
        <PageHeader title="Billing" />
        <Panel>
          <Empty title="Billing ปิดอยู่">เปิดได้ด้วย ENABLE_BILLING=true บนเซิร์ฟเวอร์ ตอนนี้รองรับเฉพาะ Stripe test mode</Empty>
        </Panel>
      </>
    );

  return (
    <>
      <PageHeader
        title="Billing"
        description={
          <span className="inline-flex items-center gap-1.5">
            <BrandIcon brand="stripe" size={14} />
            แพ็กเกจเครดิต คำสั่งซื้อ และการสมัครสมาชิก (Stripe test mode)
          </span>
        }
        actions={
          manage ? (
            <Button variant="primary" onClick={() => setEditing(null)}>
              <Plus /> เพิ่มแพ็กเกจ
            </Button>
          ) : null
        }
      />
      <div className="grid gap-6">
        <Panel>
          <PanelHeader title="แพ็กเกจเครดิต" />
          {plans.error ? (
            <QueryError error={plans.error} retry={() => void plans.refetch()} />
          ) : !plans.data ? (
            <Skeleton className="m-4 h-24" />
          ) : plans.data.plans.length === 0 ? (
            <Empty title="ยังไม่มีแพ็กเกจ" />
          ) : (
            <ul className="divide-y divide-border">
              {plans.data.plans.map((p) => (
                <li key={p.id} className="flex flex-wrap items-center gap-3 px-4 py-3 text-[13px]">
                  <div className="min-w-0 flex-1">
                    <p className="font-medium">
                      {p.name} {p.active ? <Badge tone="success">เปิดขาย</Badge> : <Badge>ปิด</Badge>}
                    </p>
                    <p className="text-muted">
                      {formatNumber(p.credits)} เครดิต · <Mono>{p.stripePriceId}</Mono>
                    </p>
                  </div>
                  <span className="num font-medium">{money(p.priceMinor, p.currency)}</span>
                  {manage ? (
                    <Button size="sm" variant="ghost" onClick={() => setEditing(p)}>
                      แก้ไข
                    </Button>
                  ) : null}
                </li>
              ))}
            </ul>
          )}
        </Panel>
        {manage ? <CreditAdjust /> : null}
        {manage ? (
          <Panel>
            <PanelHeader title="คำสั่งซื้อล่าสุด" />
            {orders.error ? (
              <QueryError error={orders.error} retry={() => void orders.refetch()} />
            ) : !orders.data ? (
              <Skeleton className="m-4 h-24" />
            ) : orders.data.orders.length === 0 ? (
              <Empty title="ยังไม่มีคำสั่งซื้อ" />
            ) : (
              <div className="overflow-x-auto">
                <table className="w-full text-[13px]">
                  <thead>
                    <tr className="text-left text-[12px] text-muted">
                      <th className="px-4 py-2 font-medium">เวลา</th>
                      <th className="px-3 py-2 font-medium">ผู้ใช้</th>
                      <th className="px-3 py-2 font-medium">ประเภท</th>
                      <th className="px-3 py-2 font-medium">สถานะ</th>
                      <th className="px-4 py-2 text-right font-medium">ยอด</th>
                    </tr>
                  </thead>
                  <tbody>
                    {orders.data.orders.map((o) => (
                      <tr key={o.id} className="border-t border-border">
                        <td className="px-4 py-2 whitespace-nowrap">{formatDateTime(o.createdAt)}</td>
                        <td className="max-w-64 truncate px-3 py-2">{o.email}</td>
                        <td className="px-3 py-2">{o.kind}</td>
                        <td className="px-3 py-2">
                          <Badge tone={o.status === "paid" ? "success" : o.status === "failed" ? "destructive" : "neutral"}>{o.status}</Badge>
                        </td>
                        <td className="num px-4 py-2 text-right">{money(o.amountMinor, o.currency)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </Panel>
        ) : null}
        {manage ? (
          <Panel>
            <PanelHeader title="การสมัครสมาชิก" />
            {subs.error ? (
              <QueryError error={subs.error} retry={() => void subs.refetch()} />
            ) : !subs.data ? (
              <Skeleton className="m-4 h-24" />
            ) : subs.data.subscriptions.length === 0 ? (
              <Empty title="ยังไม่มีผู้สมัครสมาชิก" />
            ) : (
              <ul className="divide-y divide-border">
                {subs.data.subscriptions.map((s) => (
                  <li key={`${s.userId}-${s.planId}`} className="flex items-center gap-3 px-4 py-2.5 text-[13px]">
                    <span className="min-w-0 flex-1 truncate">{s.email}</span>
                    <span className="text-muted">{s.planName ?? s.planId}</span>
                    <span className="num text-muted">{formatNumber(s.creditsPerPeriod)} เครดิต/รอบ</span>
                    <Badge tone={s.status === "active" ? "success" : "neutral"}>{s.status}</Badge>
                  </li>
                ))}
              </ul>
            )}
          </Panel>
        ) : null}
      </div>
      <PlanDialog plan={editing ?? null} open={editing !== undefined} onOpenChange={(v) => !v && setEditing(undefined)} />
    </>
  );
}
