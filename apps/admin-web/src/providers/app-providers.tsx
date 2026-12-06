"use client";

import { QueryClient, QueryClientProvider, useQuery } from "@tanstack/react-query";
import { createContext, useContext, useEffect, useState, useSyncExternalStore } from "react";
import { Toaster } from "sonner";
import { useTheme } from "next-themes";
import { api, ApiError } from "@/lib/api";
import { meSchema, type Me } from "@/lib/perms";
import { RealtimeClient, type RealtimeMessage, type RealtimeStatus } from "@/lib/realtime/client";
import { createEventHandler, keys } from "@/lib/realtime/handlers";
import { TooltipProvider } from "@/components/ui/overlay";

function makeClient() {
  return new QueryClient({
    defaultOptions: {
      queries: {
        staleTime: 30_000,
        refetchOnWindowFocus: false,
        retry: (count, error) => !(error instanceof ApiError && error.status >= 400 && error.status < 500) && count < 2,
      },
      mutations: { retry: false },
    },
  });
}

interface RealtimeState {
  status: RealtimeStatus;
  lastEventAt: number | null;
  /** Increments on every delivered event; drives the signal animation. */
  pulse: number;
}

const RealtimeContext = createContext<RealtimeState>({ status: "connecting", lastEventAt: null, pulse: 0 });
export const useRealtime = () => useContext(RealtimeContext);

function RealtimeBridge({ client, children }: { client: QueryClient; children: React.ReactNode }) {
  const [state, setState] = useState<RealtimeState>({ status: "connecting", lastEventAt: null, pulse: 0 });
  useEffect(() => {
    const realtime = new RealtimeClient();
    const handler = createEventHandler(client);
    const unsubscribe = realtime.subscribe((message: RealtimeMessage) => {
      if (message.kind === "status") setState((s) => ({ ...s, status: message.status, lastEventAt: message.lastEventAt }));
      else if (message.kind === "resync") handler.resync();
      else {
        handler.event(message.event);
        setState((s) => ({ ...s, lastEventAt: Date.now(), pulse: s.pulse + 1 }));
      }
    });
    realtime.start();
    return () => {
      unsubscribe();
      realtime.stop();
    };
  }, [client]);
  return <RealtimeContext.Provider value={state}>{children}</RealtimeContext.Provider>;
}

const MeContext = createContext<Me | undefined>(undefined);
export const useMe = () => useContext(MeContext);

function MeGate({ children }: { children: React.ReactNode }) {
  const me = useQuery({ queryKey: keys.me, queryFn: () => api("v1/admin/me", { schema: meSchema }), staleTime: 60_000 });
  if (me.isPending) return <BootScreen message="กำลังตรวจสอบสิทธิ์…" />;
  if (me.error) {
    const forbidden = me.error instanceof ApiError && me.error.forbidden;
    return (
      <BootScreen
        message={forbidden ? "บัญชีนี้ไม่ได้อยู่ในทีมผู้ดูแล ติดต่อ Owner เพื่อขอสิทธิ์" : "เชื่อมต่อ Core API ไม่ได้"}
        action={
          <a href={forbidden ? "/login?signedOut=1" : "."} className="text-sm text-primary underline-offset-4 hover:underline">
            {forbidden ? "เข้าสู่ระบบด้วยบัญชีอื่น" : "ลองอีกครั้ง"}
          </a>
        }
      />
    );
  }
  return <MeContext.Provider value={me.data}>{children}</MeContext.Provider>;
}

function BootScreen({ message, action }: { message: string; action?: React.ReactNode }) {
  return (
    <div className="grid min-h-dvh place-items-center bg-bg p-6">
      <div className="grid justify-items-center gap-3 text-center">
        {/* eslint-disable-next-line @next/next/no-img-element */}
        <img src="/brand/r9-mark.webp" alt="" className="size-10" />
        <p className="text-sm text-muted">{message}</p>
        {action}
      </div>
    </div>
  );
}

function ThemedToaster() {
  const { resolvedTheme } = useTheme();
  const mounted = useSyncExternalStore(
    () => () => undefined,
    () => true,
    () => false,
  );
  if (!mounted) return null;
  return <Toaster theme={resolvedTheme === "light" ? "light" : "dark"} position="bottom-right" toastOptions={{ className: "!rounded-[10px] !border-border !bg-surface !text-fg" }} />;
}

export function AppProviders({ children }: { children: React.ReactNode }) {
  const [client] = useState(makeClient);
  return (
    <QueryClientProvider client={client}>
      <TooltipProvider delayDuration={300}>
        <MeGate>
          <RealtimeBridge client={client}>{children}</RealtimeBridge>
        </MeGate>
        <ThemedToaster />
      </TooltipProvider>
    </QueryClientProvider>
  );
}
