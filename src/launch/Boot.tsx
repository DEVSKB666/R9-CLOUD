import { lazy, Suspense, useState, type ReactNode } from "react";
import { isUiPreview } from "../lib/api";
import { LaunchScreen, WhatsNew } from "./LaunchScreen";
import { Onboarding, needsOnboarding } from "./Onboarding";
import { needsReadiness } from "./checks";
import { useBootTasks } from "./useBootTasks";

// Neither is needed on a normal launch, so neither is in the first bundle.
const Intro = lazy(() => import("./Intro").then((m) => ({ default: m.Intro })));
const ReadinessScreen = lazy(() => import("./Readiness").then((m) => ({ default: m.ReadinessScreen })));

const INTRO_SEEN = "r9.introSeenVersion";
export const INTRO_ALWAYS = "r9.intro.always";

function read(key: string) {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

/**
 * The intro plays on first launch and after an update, or every time when the
 * user turned that on. UI-preview screenshots opt in with ?intro=1.
 */
export function shouldPlayIntro() {
  if (isUiPreview) return new URLSearchParams(location.search).get("intro") === "1";
  if (read(INTRO_ALWAYS) === "1") return true;
  return read(INTRO_SEEN) !== __APP_VERSION__;
}
function markIntroSeen() {
  try {
    localStorage.setItem(INTRO_SEEN, __APP_VERSION__);
  } catch {
    /* storage unavailable: the intro plays again next time */
  }
}

/**
 * Intro → preload (start-up work and the catalog update) → (first run) setup
 * → (first run and after an update) readiness check → what's new → app. The
 * start-up work begins immediately and runs during the intro.
 */
export function Boot({ children, intro = shouldPlayIntro() }: { children: ReactNode; intro?: boolean }) {
  const { steps, result, sync, canSkip, skip } = useBootTasks();
  const [newsDone, setNewsDone] = useState(false);
  const [introDone, setIntroDone] = useState(!intro);
  const [setupDone, setSetupDone] = useState(false);
  const [readyDone, setReadyDone] = useState(() => !needsReadiness());
  const preload = <LaunchScreen steps={steps} sync={sync} canSkip={canSkip} onSkip={skip} />;
  if (!introDone)
    return (
      <Suspense fallback={preload}>
        <Intro
          onDone={() => {
            markIntroSeen();
            setIntroDone(true);
          }}
        />
      </Suspense>
    );
  if (!result) return preload;
  if (!setupDone && needsOnboarding())
    return <Onboarding settings={result.settings} stats={result.stats} onDone={() => setSetupDone(true)} />;
  if (!readyDone)
    return (
      <Suspense fallback={preload}>
        <ReadinessScreen onDone={() => setReadyDone(true)} />
      </Suspense>
    );
  if (!newsDone && result.news && result.news.packs.length > 0)
    return <WhatsNew news={result.news} onDone={() => setNewsDone(true)} />;
  return <>{children}</>;
}
