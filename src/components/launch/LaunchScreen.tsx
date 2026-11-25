import { useEffect, useRef, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { Check, CircleAlert, LoaderCircle } from "lucide-react";
import { call } from "../../api";
import { t } from "../../i18n";
import { LogoMark } from "../art";
import type { Session, Settings, Stats } from "../../types";

export type BootResult = {
  settings: Settings | null;
  session: Session | null;
  stats: Stats | null;
  offline: boolean;
};

type StepState = "pending" | "running" | "done" | "failed";
type Step = { id: string; label: string; state: StepState; detail?: string };

const MIN_SHOW_MS = 700;
const MAX_WAIT_MS = 8000;

function withTimeout<T>(promise: Promise<T>, ms: number): Promise<T> {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("timeout")), ms);
    promise.then(
      (value) => { clearTimeout(timer); resolve(value); },
      (error) => { clearTimeout(timer); reject(error); },
    );
  });
}

/**
 * Branded launch screen: runs the real start-up work in parallel with honest
 * progress, never blocks longer than MAX_WAIT_MS, and hands the results on.
 */
export function LaunchScreen({ onReady }: { onReady: (result: BootResult) => void }) {
  const [steps, setSteps] = useState<Step[]>([
    { id: "settings", label: "Preferences", state: "pending" },
    { id: "session", label: "Account", state: "pending" },
    { id: "library", label: "Sound library", state: "pending" },
    { id: "sync", label: "Cloud catalog", state: "pending" },
  ]);
  const done = useRef(false);

  useEffect(() => {
    const started = performance.now();
    const result: BootResult = { settings: null, session: null, stats: null, offline: false };
    const set = (id: string, state: StepState, detail?: string) =>
      setSteps((list) => list.map((s) => (s.id === id ? { ...s, state, detail } : s)));
    const run = async <T,>(id: string, task: () => Promise<T>, ms: number) => {
      set(id, "running");
      try {
        const value = await withTimeout(task(), ms);
        set(id, "done");
        return value;
      } catch {
        set(id, "failed");
        return null;
      }
    };
    const finish = () => {
      if (done.current) return;
      done.current = true;
      const wait = Math.max(0, MIN_SHOW_MS - (performance.now() - started));
      setTimeout(() => onReady(result), wait);
    };
    if (!isTauri()) {
      setSteps((list) => list.map((s) => ({ ...s, state: "done" })));
      finish();
      return;
    }
    const cap = setTimeout(finish, MAX_WAIT_MS);
    void Promise.all([
      run("settings", () => call<Settings>("get_settings"), 3000).then((v) => { result.settings = v; }),
      run("session", () => call<Session>("get_session"), 6000).then((v) => { result.session = v; }),
      run("library", () => call<Stats>("library_stats"), 4000).then((v) => { result.stats = v; }),
      run("sync", () => call("refresh_catalog"), 6500).then((v) => { result.offline = v === null; }),
    ]).then(() => {
      clearTimeout(cap);
      finish();
    });
    return () => clearTimeout(cap);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const complete = steps.filter((s) => s.state === "done" || s.state === "failed").length;
  return (
    <div className="launch" role="status" aria-live="polite" aria-label={t("Starting R9-CLOUD")}>
      <div className="launch-glow" aria-hidden="true" />
      <div className="launch-card">
        <div className="launch-mark">
          <LogoMark size={64} />
          <span className="launch-ring" aria-hidden="true" />
        </div>
        <h1 className="launch-title">R9-CLOUD</h1>
        <p className="launch-sub">{t("Your sounds. Always within reach.")}</p>
        <div className="launch-bar" aria-hidden="true">
          <i style={{ width: `${(complete / steps.length) * 100}%` }} />
        </div>
        <ul className="launch-steps">
          {steps.map((step) => (
            <li key={step.id} data-state={step.state}>
              {step.state === "done" ? <Check size={14} /> : step.state === "failed" ? <CircleAlert size={14} /> : <LoaderCircle size={14} className={step.state === "running" ? "spin" : ""} />}
              <span>{t(step.label)}</span>
              {step.state === "failed" && <small>{t(step.id === "sync" ? "Offline — using saved library" : "Will retry in the app")}</small>}
            </li>
          ))}
        </ul>
      </div>
    </div>
  );
}
