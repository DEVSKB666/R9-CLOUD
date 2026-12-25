// The scene behind the app: an evening sea by default, and one for each festival.
// The choice lives beside the effects level in localStorage: it belongs to this
// computer's screen, not to the library.
import { useSyncExternalStore } from "react";

export const SCENES = [
  { id: "sunset", name: "Evening sea" },
  { id: "christmas", name: "Christmas" },
  { id: "newyear", name: "New Year" },
  { id: "chinese", name: "Chinese New Year" },
  { id: "valentine", name: "Valentine" },
  { id: "songkran", name: "Songkran" },
  { id: "halloween", name: "Halloween" },
  { id: "loykrathong", name: "Loy Krathong" },
] as const;
export type SceneId = (typeof SCENES)[number]["id"];
export type SceneChoice = SceneId | "auto";

const DAY = 86_400_000;

/** Days since the first day of the Chinese year, or null when the engine cannot tell. */
function chineseYearDay(date: Date): number | null {
  try {
    const format = new Intl.DateTimeFormat("en-u-ca-chinese", { month: "numeric", day: "numeric" });
    if (format.resolvedOptions().calendar !== "chinese") return null;
    const parts = Object.fromEntries(format.formatToParts(date).map((p) => [p.type, p.value]));
    return parts.month === "1" ? Number(parts.day) - 1 : null;
  } catch {
    return null;
  }
}

/** The full moon of November: the night of Loy Krathong, right to within a day. */
export function novemberFullMoon(year: number): number {
  const month = 29.530588853 * DAY;
  const known = Date.UTC(2000, 0, 21, 4, 40);
  return known + Math.ceil((Date.UTC(year, 10, 1) - known) / month) * month;
}

/** The festival on a day, or null. Each starts a little early, for the mood. */
export function festivalOn(date: Date): SceneId | null {
  const key = (date.getMonth() + 1) * 100 + date.getDate();
  if (key >= 1215 && key <= 1227) return "christmas";
  if (key >= 1228 || key <= 103) return "newyear";
  if (key >= 412 && key <= 416) return "songkran";
  if (key >= 1025 && key <= 1031) return "halloween";
  if (Math.abs(date.getTime() - novemberFullMoon(date.getFullYear())) <= 2.5 * DAY) return "loykrathong";
  // The eve counts, so look at tomorrow too.
  const lunar = chineseYearDay(date) ?? (chineseYearDay(new Date(date.getTime() + DAY)) === 0 ? 0 : null);
  if (lunar !== null && lunar <= 6) return "chinese";
  if (key >= 212 && key <= 214) return "valentine";
  return null;
}

interface SceneState {
  choice: SceneChoice;
  scene: SceneId;
  sound: boolean;
  volume: number;
}

const read = (key: string) => {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
};
const resolve = (choice: SceneChoice): SceneId => (choice === "auto" ? festivalOn(new Date()) ?? "sunset" : choice);

function initial(): SceneState {
  const saved = read("r9.scene");
  const choice: SceneChoice = SCENES.some((s) => s.id === saved) ? (saved as SceneId) : "auto";
  const volume = Number(read("r9.scene.volume") ?? 0.5);
  return { choice, scene: resolve(choice), sound: read("r9.scene.sound") === "1", volume: volume >= 0 && volume <= 1 ? volume : 0.5 };
}

let state = initial();
const listeners = new Set<() => void>();
const paint = () => {
  if (typeof document !== "undefined") document.documentElement.dataset.scene = state.scene;
};
paint();

export function setScene(change: Partial<Omit<SceneState, "scene">>) {
  const next = { ...state, ...change };
  next.scene = resolve(next.choice);
  if ((Object.keys(next) as (keyof SceneState)[]).every((key) => next[key] === state[key])) return;
  state = next;
  try {
    localStorage.setItem("r9.scene", state.choice);
    localStorage.setItem("r9.scene.sound", state.sound ? "1" : "0");
    localStorage.setItem("r9.scene.volume", String(state.volume));
  } catch {
    /* storage unavailable: the choice lasts until the app closes */
  }
  paint();
  listeners.forEach((listener) => listener());
}
// The app can stay open for days: look at the date again when its window comes back.
if (typeof window !== "undefined") window.addEventListener("focus", () => setScene({}));

const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => void listeners.delete(listener);
};
export const useScene = () => useSyncExternalStore(subscribe, () => state, () => state);
