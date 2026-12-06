/** Only same-site paths survive as a post-login destination. */
export function safeNext(value: string | null | undefined): string {
  if (!value || value.length > 300) return "/";
  if (!value.startsWith("/") || value.startsWith("//") || value.startsWith("/\\") || value.startsWith("/api/")) return "/";
  if (/[\u0000-\u001f]/.test(value)) return "/";
  return value;
}
