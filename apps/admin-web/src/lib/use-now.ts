import { useSyncExternalStore } from "react";

/** One shared clock for "how long ago" text, ticking every 5 s while anything reads it. */
let current = 0;
const listeners = new Set<() => void>();
let timer: ReturnType<typeof setInterval> | null = null;

function subscribe(listener: () => void) {
  listeners.add(listener);
  if (!timer) {
    current = Date.now();
    timer = setInterval(() => {
      current = Date.now();
      for (const l of listeners) l();
    }, 5000);
  }
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0 && timer) {
      clearInterval(timer);
      timer = null;
    }
  };
}

/** The current time, refreshed every few seconds; 0 before the first render on the client. */
export function useNow(): number {
  return useSyncExternalStore(subscribe, () => current, () => 0);
}
