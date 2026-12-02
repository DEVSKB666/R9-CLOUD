import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { call, errorMessage } from "../../lib/api";
import { t } from "../../lib/i18n";
import { Options, run, type OptionInput, type Result } from "../../lib/chords/engine";
import { readMidi, writeMidi } from "../../lib/chords/midi";
import type { RawNote } from "../../lib/chords/segment";

export interface BassSource {
  name: string;
  notes: RawNote[];
  ppq: number;
  tsnum: number;
  tsden: number;
  bpm: number | null;
  example?: string;
}

export interface Daw {
  id: string;
  name: string;
  installed: boolean;
  path: string | null;
  icon: string | null;
  opensMidi: boolean;
}

export interface FlScript {
  flFound: boolean;
  installed: boolean;
  upToDate: boolean;
  path: string | null;
}

const PPQ = 96;
/** FL Studio numbering: 60 = C5, so these basses sit around C3 = 36. */
const [C, , D, , E, F, , G, , A, , B] = Array.from({ length: 12 }, (_, i) => 36 + i);
const beats = (...notes: [number, number, number][]): RawNote[] =>
  notes.map(([p, s, l]) => [p, Math.round(s * PPQ), Math.round(l * PPQ)]);
const bars = (...pitches: number[]) => beats(...pitches.map((p, i) => [p, i * 4, 4] as [number, number, number]));

export const EXAMPLES: { id: string; name: string; bpm: number; notes: RawNote[] }[] = [
  { id: "edm", name: "EDM · A F C G", bpm: 128, notes: bars(A - 12, F - 12, C, G - 12) },
  { id: "pop", name: "Pop · C G A F", bpm: 100, notes: bars(C, G - 12, A - 12, F - 12) },
  {
    id: "cliche",
    name: "Descending line · C B A G",
    bpm: 90,
    notes: beats([C, 0, 2], [B - 12, 2, 2], [A - 12, 4, 2], [G - 12, 6, 2], [F - 12, 8, 2], [E - 12, 10, 2], [D, 12, 2], [G - 12, 14, 2]),
  },
  {
    id: "walking",
    name: "Walking bass",
    bpm: 110,
    notes: beats(...[C, E, G, A, F - 12, A - 12, C, A - 12, D, F, A - 12, C, G - 12, B - 12, D, F].map((p, i) => [p, i, 1] as [number, number, number])),
  },
  {
    id: "trap",
    name: "Trap 808",
    bpm: 140,
    notes: beats(
      [A - 12, 0, 0.75], [A - 12, 1.5, 0.5], [A - 12, 2.5, 1.5],
      [F - 12, 4, 0.75], [F - 12, 5.5, 0.5], [F - 12, 6.5, 1.5],
      [C, 8, 0.75], [C, 9.5, 0.5], [C, 10.5, 1.5],
      [G - 12, 12, 0.75], [G - 12, 13.5, 0.5], [E - 12, 14.5, 1.5],
    ),
  },
  {
    id: "pedal",
    name: "Pedal (one long note)",
    bpm: 124,
    notes: beats([A - 12, 0, 16]),
  },
];

/** Default "walking" feel: chords hit with the bass, change with its main notes,
 *  and stay in the song's key. */
export const DEFAULT_OPTIONS: OptionInput = {
  style: "EDM / Future Bass",
  spice: 0,
  mood: 0,
  variation: 0,
  extensions: "auto",
  change: "auto",
  voicing: null,
  rhythm: "Follow bass",
  strictKey: true,
  voices: 4,
  register: 67,
  keyRoot: null,
  keyMode: null,
};

const STORE = "r9.chords.options.v2";
function loadOptions(): OptionInput {
  try {
    const raw = localStorage.getItem(STORE);
    return raw ? { ...DEFAULT_OPTIONS, ...JSON.parse(raw) } : DEFAULT_OPTIONS;
  } catch {
    return DEFAULT_OPTIONS;
  }
}

function exampleSource(id: string): BassSource {
  const example = EXAMPLES.find((e) => e.id === id) ?? EXAMPLES[0];
  return { name: example.name, notes: example.notes, ppq: PPQ, tsnum: 4, tsden: 4, bpm: example.bpm, example: example.id };
}

export function useChords(notify: (message: string, error?: boolean) => void) {
  const [source, setSource] = useState<BassSource>(() => exampleSource("edm"));
  const [options, setOptionsState] = useState<OptionInput>(loadOptions);
  const [includeBass, setIncludeBass] = useState(false);
  const [daws, setDaws] = useState<Daw[] | null>(null);
  const [fl, setFl] = useState<FlScript | null>(null);
  const [filePath, setFilePath] = useState<string | null>(null);
  const writing = useRef<Promise<string | null> | null>(null);

  const setOptions = useCallback((patch: Partial<OptionInput>) => {
    setOptionsState((current) => {
      const next = { ...current, ...patch };
      try {
        localStorage.setItem(STORE, JSON.stringify(next));
      } catch {
        /* storage unavailable: settings last for this session */
      }
      return next;
    });
  }, []);

  const result: Result = useMemo(
    () => run(source.notes, source.ppq, source.tsnum, source.tsden, new Options(options)),
    [source, options],
  );

  const midi = useMemo(() => {
    const notes = result.events.map((e) => ({ pitch: e.pitch, time: e.time, length: e.length, velocity: e.velocity }));
    if (includeBass) for (const [pitch, time, length] of result.bass) notes.push({ pitch, time, length, velocity: 0.85 });
    return writeMidi(notes, { ppq: result.ppq, tsnum: source.tsnum, tsden: source.tsden, bpm: source.bpm, name: "R9 Chords" });
  }, [result, includeBass, source]);

  const fileName = useMemo(() => {
    const symbols = result.names.slice(0, 4).map(([, n]) => n).join(" ");
    return `${source.name} - ${symbols}`.replace(/[^\p{L}\p{N} #()_-]+/gu, " ");
  }, [result, source.name]);

  // Keep a MIDI file of the current chords on disk, so drag-out can start
  // instantly while the mouse button is still down.
  const ensureFile = useCallback(async (): Promise<string | null> => {
    if (!isTauri() || !result.events.length) return null;
    const pending = call<string>("chords_write_midi", { name: fileName, bytes: Array.from(midi) })
      .then((path) => {
        setFilePath(path);
        return path;
      })
      .catch((e) => {
        notify(errorMessage(e), true);
        return null;
      });
    writing.current = pending;
    return pending;
  }, [fileName, midi, notify, result.events.length]);

  useEffect(() => {
    setFilePath(null);
    const timer = window.setTimeout(() => void ensureFile(), 350);
    return () => window.clearTimeout(timer);
  }, [ensureFile]);

  const refreshDaws = useCallback(async () => {
    if (!isTauri()) {
      setDaws([]);
      return;
    }
    try {
      const [found, script] = await Promise.all([call<Daw[]>("chords_daws"), call<FlScript>("chords_fl_script")]);
      setDaws(found);
      setFl(script);
    } catch (e) {
      setDaws([]);
      notify(errorMessage(e), true);
    }
  }, [notify]);

  useEffect(() => {
    void refreshDaws();
  }, [refreshDaws]);

  const loadMidiBytes = useCallback(
    (name: string, bytes: number[] | Uint8Array) => {
      try {
        const file = readMidi(bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes));
        if (!file.notes.length) {
          notify(t("This MIDI file has no notes."), true);
          return;
        }
        setSource({ name, notes: file.notes, ppq: file.ppq, tsnum: file.tsnum, tsden: file.tsden, bpm: file.bpm });
      } catch (e) {
        notify(errorMessage(e), true);
      }
    },
    [notify],
  );

  const pickMidi = useCallback(async () => {
    try {
      const picked = await call<{ name: string; bytes: number[] } | null>("chords_pick_midi");
      if (picked) loadMidiBytes(picked.name, picked.bytes);
    } catch (e) {
      notify(errorMessage(e), true);
    }
  }, [loadMidiBytes, notify]);

  const openDroppedFile = useCallback(
    async (path: string) => {
      try {
        const picked = await call<{ name: string; bytes: number[] }>("chords_read_midi", { path });
        loadMidiBytes(picked.name, picked.bytes);
      } catch (e) {
        notify(errorMessage(e), true);
      }
    },
    [loadMidiBytes, notify],
  );

  const currentFile = useCallback(async () => filePath ?? (await (writing.current ?? ensureFile())), [ensureFile, filePath]);

  const openInDaw = useCallback(
    async (daw: Daw) => {
      try {
        const path = daw.opensMidi ? await currentFile() : null;
        await call("chords_open_in_daw", { id: daw.id, path });
        notify(
          daw.opensMidi
            ? `${t("Opening the chords in")} ${daw.name}`
            : `${daw.name} ${t("is opening. Drag the chords from the MIDI handle into a track.")}`,
        );
      } catch (e) {
        notify(errorMessage(e), true);
      }
    },
    [currentFile, notify],
  );

  const installFl = useCallback(async () => {
    try {
      const status = await call<FlScript>("chords_install_fl_script");
      setFl(status);
      notify(t("Added to FL Studio: piano roll > Tools > Scripts > R9 Bass to Chords"));
    } catch (e) {
      notify(errorMessage(e), true);
    }
  }, [notify]);

  const saveMidi = useCallback(async () => {
    const path = await currentFile();
    if (!path) return;
    try {
      const saved = await call<string | null>("chords_save_midi", { path });
      if (saved) notify(t("MIDI saved."));
    } catch (e) {
      notify(errorMessage(e), true);
    }
  }, [currentFile, notify]);

  const reveal = useCallback(async () => {
    const path = await currentFile();
    if (path) await call("chords_reveal", { path }).catch((e) => notify(errorMessage(e), true));
  }, [currentFile, notify]);

  return {
    source,
    setExample: (id: string) => setSource(exampleSource(id)),
    options,
    setOptions,
    result,
    includeBass,
    setIncludeBass,
    daws,
    fl,
    filePath,
    pickMidi,
    openDroppedFile,
    openInDaw,
    installFl,
    saveMidi,
    reveal,
    refreshDaws,
  };
}
