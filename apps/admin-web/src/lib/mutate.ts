"use client";

import { useMutation, useQueryClient, type QueryKey } from "@tanstack/react-query";
import { toast } from "sonner";
import { ApiError } from "./api";

/**
 * A mutation that reports its outcome in the interface's words and marks the
 * given views stale. The realtime stream refreshes other open tabs.
 */
export function useAction<TInput, TResult>(fn: (input: TInput) => Promise<TResult>, options: { success: string | ((result: TResult) => string); invalidate?: QueryKey[] }) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: fn,
    onSuccess: (result) => {
      toast.success(typeof options.success === "function" ? options.success(result) : options.success);
      for (const key of options.invalidate ?? []) void client.invalidateQueries({ queryKey: key });
    },
    onError: (error) => {
      toast.error(errorMessage(error));
    },
  });
}

export function errorMessage(error: unknown): string {
  if (error instanceof ApiError) {
    if (error.code === "MFA_REQUIRED") return "ต้องยืนยัน MFA ก่อน ไปที่ Security Center > MFA";
    if (error.code === "SEARCH_PROVIDER_REJECTED") return "Serper ปฏิเสธคำขอ กรุณาตรวจ API key และเครดิตในบัญชี Serper";
    if (error.code === "SEARCH_PROVIDER_UNAVAILABLE") return "Serper ใช้งานไม่ได้ชั่วคราว ลองใหม่อีกครั้ง";
    if (error.code === "MODULE_DISABLED") return "โมดูลนี้ถูกปิดไว้ใน Settings";
    if (error.status === 403) return "บทบาทของคุณไม่มีสิทธิ์ทำรายการนี้";
    if (error.status === 409) return error.message;
    if (error.status === 429) return "ทำรายการถี่เกินไป รอสักครู่แล้วลองใหม่";
    return error.message;
  }
  return error instanceof Error ? error.message : "ทำรายการไม่สำเร็จ";
}
