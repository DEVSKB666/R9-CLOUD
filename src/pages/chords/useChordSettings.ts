import { useCallback, useState } from "react";
import type { OptionInput } from "../../lib/chords/engine";

/** What a new user gets: chords that hit with the bass, change with its main
 *  notes and stay in the song's key. */
export const DEFAULT_OPTIONS: OptionInput = {
  style: "Basic",
  spice: 0,
  mood: 0,
  variation: 0,
  extensions: "auto",
  change: "auto",
  voicing: null,
  rhythm: "Sam Cha",
  strictKey: true,
  voices: 4,
  register: 67,
  velocity: 0.78,
  humanize: 0.2,
  keyRoot: null,
  keyMode: null,
};

const STORE = "r9.chords.options.v4";
/** Before Basic + Sam Cha became the default: kept, except style and rhythm. */
const OLD_STORES = ["r9.chords.options.v3", "r9.chords.options.v2"];

function load(): OptionInput {
  try {
    const raw = localStorage.getItem(STORE);
    if (raw) return { ...DEFAULT_OPTIONS, ...JSON.parse(raw) };
    const old = OLD_STORES.map((key) => localStorage.getItem(key)).find(Boolean);
    return old ? { ...DEFAULT_OPTIONS, ...JSON.parse(old), style: DEFAULT_OPTIONS.style, rhythm: DEFAULT_OPTIONS.rhythm, voicing: null } : DEFAULT_OPTIONS;
  } catch {
    return DEFAULT_OPTIONS;
  }
}

function store(options: OptionInput) {
  try {
    localStorage.setItem(STORE, JSON.stringify(options));
  } catch {
    /* storage unavailable: settings last for this session */
  }
}

/** The chord style the FL shortcut uses, kept between launches. */
export function useChordSettings() {
  const [options, setState] = useState<OptionInput>(load);
  const setOptions = useCallback((patch: Partial<OptionInput>) => {
    setState((current) => {
      const next = { ...current, ...patch };
      store(next);
      return next;
    });
  }, []);
  const reset = useCallback(() => {
    store(DEFAULT_OPTIONS);
    setState(DEFAULT_OPTIONS);
  }, []);
  const changed = JSON.stringify({ ...DEFAULT_OPTIONS, ...options }) !== JSON.stringify(DEFAULT_OPTIONS);
  return { options, setOptions, reset, changed };
}
