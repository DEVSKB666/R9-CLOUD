import Link from "next/link";

export default function NotFound() {
  return (
    <main className="grid min-h-dvh place-items-center bg-bg p-6 text-center">
      <div>
        <h1 className="text-lg font-semibold">ไม่พบหน้านี้</h1>
        <p className="mt-1 text-sm text-muted">ลิงก์อาจผิด หรือคุณไม่มีสิทธิ์เข้าถึงส่วนนี้</p>
        <Link href="/" className="mt-4 inline-block text-sm text-primary hover:underline">
          กลับไปหน้า Overview
        </Link>
      </div>
    </main>
  );
}
