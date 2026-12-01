import { useState, type ReactNode } from "react";
import { isUiPreview } from "../lib/api";
import { Intro } from "./Intro";
import { LaunchScreen } from "./LaunchScreen";
import { Onboarding, needsOnboarding } from "./Onboarding";
import { useBootTasks } from "./useBootTasks";

/** The intro plays on every launch; UI-preview screenshots opt in with ?intro=1. */
export function shouldPlayIntro() {
  if (isUiPreview) return new URLSearchParams(location.search).get("intro") === "1";
  return true;
}

/**
 * Intro → (only if start-up work is still running) launch screen → (first run)
 * setup → app. The start-up work begins immediately and runs during the intro.
 */
export function Boot({ children, intro = shouldPlayIntro() }: { children: ReactNode; intro?: boolean }) {
  const { steps, result } = useBootTasks();
  const [introDone, setIntroDone] = useState(!intro);
  const [setupDone, setSetupDone] = useState(false);
  if (!introDone) return <Intro onDone={() => setIntroDone(true)} />;
  if (!result) return <LaunchScreen steps={steps} />;
  if (!setupDone && needsOnboarding())
    return <Onboarding settings={result.settings} stats={result.stats} onDone={() => setSetupDone(true)} />;
  return <>{children}</>;
}
