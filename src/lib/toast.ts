/** App-wide notifications, shown top right by <Toaster>. Any code may call
 * `toast()`; pages usually go through the workspace's `notify()`. */

export type ToastKind = "success" | "error" | "info";

export interface Toast {
  id: number;
  kind: ToastKind;
  message: string;
  /** Optional bold first line. */
  title?: string;
  /** Milliseconds before it slides away (0 = stays until closed). */
  duration: number;
  /** A pack that just arrived: the card shows its cover and opens it. */
  pack?: ArrivedPack;
}

export interface ArrivedPack {
  name: string;
  count: number;
  /** All of its sounds are new (not more sounds for a pack you had). */
  newPack: boolean;
  coverAssetId?: string | null;
  color?: string;
  open: () => void;
}

const MAX = 4;
const DURATION: Record<ToastKind, number> = { success: 4500, info: 4500, error: 8000 };

let toasts: Toast[] = [];
let nextId = 1;
const listeners = new Set<() => void>();

function emit() {
  for (const listener of listeners) listener();
}

export function toast(message: string, kind: ToastKind = "success", options: { title?: string; duration?: number } = {}) {
  const duration = options.duration ?? DURATION[kind];
  // The same message again replaces the old one, so a repeated event shows once.
  const rest = toasts.filter((t) => !(t.message === message && t.kind === kind && t.title === options.title));
  const item: Toast = { id: nextId++, kind, message, title: options.title, duration };
  toasts = [...rest, item].slice(-MAX);
  emit();
  return item.id;
}

/** A card for a pack that just arrived; a pack already shown is updated. */
export function packToast(pack: ArrivedPack) {
  const rest = toasts.filter((t) => t.pack?.name !== pack.name);
  const item: Toast = { id: nextId++, kind: "info", message: pack.name, pack, duration: 10_000 };
  toasts = [...rest, item].slice(-MAX);
  emit();
  return item.id;
}

export function dismissToast(id: number) {
  const left = toasts.filter((t) => t.id !== id);
  if (left.length !== toasts.length) {
    toasts = left;
    emit();
  }
}

export function clearToasts() {
  toasts = [];
  emit();
}

export function subscribeToasts(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function getToasts() {
  return toasts;
}
