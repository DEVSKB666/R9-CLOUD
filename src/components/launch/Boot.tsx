import { useState, type ReactNode } from "react";
import { LaunchScreen, type BootResult } from "./LaunchScreen";
import { Onboarding, needsOnboarding } from "./Onboarding";

/** Launch screen → (first run) setup → app. */
export function Boot({ children }: { children: ReactNode }) {
  const [phase, setPhase] = useState<"launch" | "setup" | "app">("launch");
  const [boot, setBoot] = useState<BootResult | null>(null);
  if (phase === "launch")
    return (
      <LaunchScreen
        onReady={(result) => {
          setBoot(result);
          setPhase(needsOnboarding() ? "setup" : "app");
        }}
      />
    );
  if (phase === "setup")
    return <Onboarding settings={boot?.settings ?? null} stats={boot?.stats ?? null} onDone={() => setPhase("app")} />;
  return <>{children}</>;
}
