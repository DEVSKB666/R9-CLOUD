import { invoke, isTauri } from "@tauri-apps/api/core";
import { t } from "./i18n";
import { clearRemoteCache, invalidateFor, revalidate, setCacheScope } from "./remoteCache";
export const isUiPreview =
  import.meta.env.DEV &&
  !isTauri() &&
  new URLSearchParams(location.search).get("preview") === "1";
export async function call<T>(
  command: string,
  args: Record<string, unknown> = {},
): Promise<T> {
  if (import.meta.env.DEV && isUiPreview)
    return (await import("../preview/bridge")).previewCall(
      command,
      args,
    ) as Promise<T>;
  if (!isTauri())
    throw new Error(
      "Open R9-CLOUD desktop to use your library. Start with npm run desktop.",
    );
  const result = await invoke<T>(command, args);
  // Cached backend data belongs to one account.
  if (command === "sign_out" || command === "sign_in_google") clearRemoteCache();
  if (command === "get_session") {
    const session = result as { authenticated?: boolean; userId?: string } | null;
    setCacheScope(session?.authenticated && session.userId ? session.userId : "anon");
  }
  return result;
}
export async function remote<T = Record<string, unknown>>(
  method: string,
  path: string,
  body?: unknown,
): Promise<T> {
  const send = () => call<T>("remote_request", { method, path, body: body ?? null });
  // GETs share an identical request in flight and refresh the page cache;
  // writes clear the cached data of the same resource.
  if (method === "GET") return revalidate(path, send);
  const result = await send();
  invalidateFor(path);
  return result;
}
/** Opens the Admin Web (admin.r9clubradio.com) in the system browser; owners manage the service there. */
export function openAdminWeb(): Promise<void> {
  return call<void>("open_admin_web");
}
export function bytes(value: number): string {
  if (!Number.isFinite(value) || value <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const n = Math.min(4, Math.floor(Math.log(value) / Math.log(1024)));
  return `${(value / 1024 ** n).toFixed(n > 1 ? 1 : 0)} ${units[n]}`;
}
export function time(value: number): string {
  if (!Number.isFinite(value)) return "0:00";
  const n = Math.max(0, Math.floor(value));
  return `${Math.floor(n / 60)}:${String(n % 60).padStart(2, "0")}`;
}
export const errorMessage = (error: unknown) => {
  const message = error instanceof Error ? error.message : String(error);
  if (/error sending request for url|connection refused|failed to connect|dns error|tcp connect error/i.test(message))
    return t("Cannot reach the R9-CLOUD server. Check your connection and try again.");
  const disk = /^Not enough disk space: ([\d.]+ GB) free, ([\d.]+ GB) needed/.exec(message);
  if (disk)
    return t("Not enough disk space: {free} free, {needed} needed. Free up space or choose another folder in Settings.")
      .replace("{free}", disk[1])
      .replace("{needed}", disk[2]);
  return message;
};
