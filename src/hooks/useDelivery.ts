import { useCallback, useEffect, useRef, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { call, errorMessage } from "../lib/api";
import { isOnThisComputer, requireAccount } from "../lib/account";
/** What a transfer needs to know about a file. */
export interface Deliverable {
  id: string;
  version?: string;
  source?: string;
  localAvailable?: boolean;
}
export interface Transfer {
  id: string;
  state:
    | "requesting"
    | "downloading"
    | "verifying"
    | "preparing"
    | "ready"
    | "error";
  received?: number;
  total?: number;
  error?: string;
}
export type DeliveryTransport = (
  command: string,
  args?: Record<string, unknown>,
) => Promise<unknown>;
export function useDelivery(
  notify: (message: string, error?: boolean) => void,
  refresh: () => Promise<void>,
  invoke: DeliveryTransport = call,
  assetKind: "sample" | "preset" = "sample",
) {
  const [transfers, setTransfers] = useState<Record<string, Transfer>>({});
  const [preparing, setPreparing] = useState("");
  const gesture = useRef<string | null>(null);
  useEffect(() => {
    const release = () => {
      const id = gesture.current;
      if (id) {
        gesture.current = null;
        void invoke("cancel_sample_drag", { gestureId: id }).catch(() => {});
      }
    };
    window.addEventListener("pointerup", release);
    window.addEventListener("pointercancel", release);
    window.addEventListener("blur", release);
    return () => {
      release();
      window.removeEventListener("pointerup", release);
      window.removeEventListener("pointercancel", release);
      window.removeEventListener("blur", release);
    };
  }, [invoke]);
  useEffect(() => {
    if (!isTauri()) return;
    const listener = listen<Transfer>("transfer-progress", (e) =>
      setTransfers((v) => ({ ...v, [e.payload.id]: e.payload })),
    );
    return () => {
      void listener.then((f) => f());
    };
  }, []);
  const prepareRef = useRef<(sample: Deliverable) => Promise<void>>(async () => {});
  const prepare = useCallback(
    async (sample: Deliverable): Promise<void> => {
      if (!isOnThisComputer(sample) && !requireAccount(() => void prepareRef.current(sample))) return;
      setPreparing(sample.id);
      try {
        await invoke(`prepare_${assetKind}`, { id: sample.id, ...(sample.version ? { version: sample.version } : {}) });
        notify("Ready to drag. This file stays in your permanent library.");
        await refresh();
      } catch (e) {
        notify(errorMessage(e), true);
      } finally {
        setPreparing("");
      }
    },
    [notify, refresh, invoke, assetKind],
  );
  prepareRef.current = prepare;
  const drag = useCallback(
    async (sample: Deliverable): Promise<void> => {
      // The gesture is over once sign-in is done, so continue by preparing the file.
      if (!isOnThisComputer(sample) && !requireAccount(() => void prepareRef.current(sample))) return;
      const id = crypto.randomUUID();
      gesture.current = id;
      try {
        const result = (await invoke(`start_${assetKind}_drag`, {
          id: sample.id,
          gestureId: id,
          ...(sample.version ? { version: sample.version } : {}),
        })) as { status: string };
        if (result.status === "prepared")
          notify(assetKind === "preset" && !sample.version ? "Ready. Drag this preset into FL Studio." : "Ready. Drag this sound into your DAW.");
        await refresh();
      } catch (e) {
        notify(errorMessage(e), true);
      } finally {
        if (gesture.current === id) gesture.current = null;
      }
    },
    [notify, refresh, invoke, assetKind],
  );
  return { transfers, preparing, drag, prepare };
}
