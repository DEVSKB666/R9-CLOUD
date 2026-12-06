import type { Metadata } from "next";
import { safeNext } from "@/lib/safe-next";

export const metadata: Metadata = { title: "เข้าสู่ระบบ" };

const MESSAGES: Record<string, { tone: "error" | "info"; text: string }> = {
  not_staff: { tone: "error", text: "บัญชี Google นี้ไม่ได้อยู่ในทีมผู้ดูแล ให้ Owner เพิ่มคุณใน Security Center ก่อน แล้วเข้าสู่ระบบอีกครั้ง" },
  denied: { tone: "error", text: "Google ไม่ได้อนุญาตการเข้าสู่ระบบ ลองอีกครั้ง" },
  expired: { tone: "error", text: "ลิงก์เข้าสู่ระบบหมดอายุ (5 นาที) เริ่มใหม่อีกครั้ง" },
  busy: { tone: "error", text: "มีคนเข้าสู่ระบบพร้อมกันมาก ลองใหม่ในอีกสักครู่" },
  unavailable: { tone: "error", text: "เชื่อมต่อ Core API ไม่ได้ ตรวจสอบสถานะเซิร์ฟเวอร์แล้วลองอีกครั้ง" },
};

export default async function LoginPage({ searchParams }: { searchParams: Promise<Record<string, string | string[] | undefined>> }) {
  const params = await searchParams;
  const one = (v: string | string[] | undefined) => (Array.isArray(v) ? v[0] : v);
  const next = safeNext(one(params.next));
  const error = one(params.error);
  const message = error ? (MESSAGES[error] ?? MESSAGES.denied!) : one(params.expired) ? { tone: "info" as const, text: "เซสชันหมดอายุ เข้าสู่ระบบอีกครั้งเพื่อทำงานต่อ" } : one(params.signedOut) ? { tone: "info" as const, text: "ออกจากระบบแล้ว" } : null;

  return (
    <main className="grid min-h-dvh bg-bg lg:grid-cols-[1fr_minmax(420px,520px)]">
      <section className="relative hidden overflow-hidden border-r border-border lg:block" aria-hidden>
        {/* Level meter: the console's signal motif, static here. */}
        <div className="absolute inset-x-12 bottom-16 flex h-56 items-end gap-[6px] opacity-80">
          {Array.from({ length: 48 }, (_, i) => {
            const h = 18 + Math.round(70 * Math.abs(Math.sin(i * 0.37) * Math.cos(i * 0.11)));
            return <span key={i} className="flex-1 rounded-[2px] bg-border" style={{ height: `${h}%` }} />;
          })}
        </div>
        <div className="absolute top-12 left-12 flex items-center gap-3">
          {/* eslint-disable-next-line @next/next/no-img-element */}
          <img src="/brand/r9cloud-logo.webp" alt="" className="h-8 w-auto" />
        </div>
      </section>
      <section className="flex items-center justify-center p-6">
        <div className="w-full max-w-sm">
          {/* eslint-disable-next-line @next/next/no-img-element */}
          <img src="/brand/r9-mark.webp" alt="R9-CLOUD" className="mb-8 size-10 rounded-[8px]" />
          <h1 className="text-[22px] font-semibold tracking-[-0.01em]">เข้าสู่ R9-CLOUD Admin</h1>
          <p className="mt-2 text-sm text-muted">สำหรับทีมผู้ดูแลเท่านั้น ใช้บัญชี Google เดียวกับที่ลงชื่อเข้าแอป R9-CLOUD</p>
          {message ? (
            <p role={message.tone === "error" ? "alert" : "status"} className={`mt-6 rounded-[var(--radius-control)] border px-3 py-2.5 text-[13px] ${message.tone === "error" ? "border-destructive/40 bg-destructive-soft text-fg" : "border-border bg-surface text-muted"}`}>
              {message.text}
            </p>
          ) : null}
          <a
            href={`/api/auth/login?next=${encodeURIComponent(next)}`}
            className="mt-6 flex h-10 w-full items-center justify-center gap-2.5 rounded-[var(--radius-control)] bg-primary text-sm font-medium text-primary-fg hover:bg-primary/90"
          >
            <svg viewBox="0 0 24 24" className="size-4" aria-hidden>
              <path fill="currentColor" d="M21.35 11.1H12v2.98h5.35c-.23 1.44-1.66 4.22-5.35 4.22-3.22 0-5.85-2.67-5.85-5.96S8.78 6.38 12 6.38c1.83 0 3.06.78 3.76 1.45l2.57-2.47C16.68 3.82 14.55 2.9 12 2.9 6.98 2.9 2.9 6.98 2.9 12s4.08 9.1 9.1 9.1c5.25 0 8.73-3.69 8.73-8.89 0-.6-.07-1.05-.15-1.51Z" />
            </svg>
            เข้าสู่ระบบด้วย Google
          </a>
          <p className="mt-6 text-[12px] text-subtle">เซสชันมีอายุสูงสุด 12 ชั่วโมง การกระทำทั้งหมดถูกบันทึกใน Audit log</p>
        </div>
      </section>
    </main>
  );
}
