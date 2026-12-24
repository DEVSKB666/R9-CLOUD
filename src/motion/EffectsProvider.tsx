import { isTauri } from "@tauri-apps/api/core";
import { call } from "../lib/api";
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";

/** How much decorative motion the app may use.
 * full    – WebGL backgrounds, text effects, sparks, tilt
 * reduced – static backgrounds, short fades only
 * off     – no decorative motion at all (also used when WebGL is unavailable, e.g. tests) */
export type EffectsLevel = "full" | "reduced" | "off";
export type EffectsChoice = EffectsLevel | "auto";

const STORAGE_KEY = "r9.effects";
/** Where the choice was kept before the R9 CLOUD rename. */
const LEGACY_STORAGE_KEY = "samplevault.effects";

function readChoice(): EffectsChoice {
  try {
    let value = localStorage.getItem(STORAGE_KEY);
    if (value === null) {
      value = localStorage.getItem(LEGACY_STORAGE_KEY);
      if (value !== null) {
        localStorage.setItem(STORAGE_KEY, value);
        localStorage.removeItem(LEGACY_STORAGE_KEY);
      }
    }
    if (value === "full" || value === "reduced" || value === "off") return value;
  } catch {
    /* storage unavailable */
  }
  return "auto";
}

/** A computer with 8 GB or less: "Automatic" then means calm. Remembered, so the
 *  next launch starts calm instead of switching after the first frames. */
const LIGHT_KEY = "r9.effects.light";
const LIGHT_MEMORY_GB = 8;
function rememberedLight() {
  try {
    return localStorage.getItem(LIGHT_KEY) === "1";
  } catch {
    return false;
  }
}

function webglAvailable() {
  try {
    const canvas = document.createElement("canvas");
    return !!(canvas.getContext("webgl2") || canvas.getContext("webgl"));
  } catch {
    return false;
  }
}

function prefersReducedMotion() {
  try {
    return matchMedia("(prefers-reduced-motion: reduce)").matches;
  } catch {
    return false;
  }
}

type EffectsContextValue = {
  /** Resolved level used by components. */
  level: EffectsLevel;
  /** What the user picked in Settings. */
  choice: EffectsChoice;
  setChoice: (choice: EffectsChoice) => void;
  /** Icons may move briefly. Cheap, so a computer with little memory keeps it. */
  iconMotion: boolean;
  /** True when WebGL scenes may render. */
  webgl: boolean;
  /** True while the window is visible. Scenes pause when hidden. */
  visible: boolean;
};

const EffectsContext = createContext<EffectsContextValue>({
  level: "off",
  choice: "auto",
  setChoice: () => {},
  iconMotion: false,
  webgl: false,
  visible: true,
});

export function EffectsProvider({ children }: { children: ReactNode }) {
  const [choice, setChoiceState] = useState<EffectsChoice>(readChoice);
  const [webgl] = useState(webglAvailable);
  const [reduced, setReduced] = useState(prefersReducedMotion);
  const [appReduced, setAppReduced] = useState(false);
  const [light, setLight] = useState(rememberedLight);
  const [visible, setVisible] = useState(
    () => typeof document === "undefined" || document.visibilityState !== "hidden",
  );

  useEffect(() => {
    if (!isTauri()) return;
    void call<number | null>("mac_memory_gb").then((gb) => {
      const next = typeof gb === "number" && gb > 0 && gb <= LIGHT_MEMORY_GB;
      setLight(next);
      try {
        localStorage.setItem(LIGHT_KEY, next ? "1" : "0");
      } catch {
        /* storage unavailable */
      }
    }).catch(() => {});
  }, []);

  useEffect(() => {
    let query: MediaQueryList | undefined;
    try {
      query = matchMedia("(prefers-reduced-motion: reduce)");
    } catch {
      return;
    }
    const change = () => setReduced(query!.matches);
    query.addEventListener?.("change", change);
    return () => query?.removeEventListener?.("change", change);
  }, []);

  useEffect(() => {
    const change = (event: Event) => {
      const detail = (event as CustomEvent<{ reduceMotion?: boolean }>).detail;
      setAppReduced(!!detail?.reduceMotion);
    };
    const visibility = () => setVisible(document.visibilityState !== "hidden");
    window.addEventListener("r9-preferences", change);
    document.addEventListener("visibilitychange", visibility);
    return () => {
      window.removeEventListener("r9-preferences", change);
      document.removeEventListener("visibilitychange", visibility);
    };
  }, []);

  const setChoice = useCallback((next: EffectsChoice) => {
    setChoiceState(next);
    try {
      if (next === "auto") localStorage.removeItem(STORAGE_KEY);
      else localStorage.setItem(STORAGE_KEY, next);
    } catch {
      /* storage unavailable */
    }
  }, []);

  const level: EffectsLevel = !webgl
    ? "off"
    : choice !== "auto"
      ? choice
      : reduced || appReduced || light
        ? "reduced"
        : "full";

  const iconMotion = !reduced && !appReduced && (choice === "auto" || choice === "full");

  useEffect(() => {
    document.documentElement.dataset.effects = level;
  }, [level]);

  const value = useMemo(
    () => ({ level, choice, setChoice, iconMotion, webgl, visible }),
    [level, choice, setChoice, iconMotion, webgl, visible],
  );
  return <EffectsContext.Provider value={value}>{children}</EffectsContext.Provider>;
}

export const useEffects = () => useContext(EffectsContext);
/** Shorthand: true when full decorative motion is allowed. */
export const useFullEffects = () => useContext(EffectsContext).level === "full";
