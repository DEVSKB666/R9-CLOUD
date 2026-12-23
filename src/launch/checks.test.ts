import { describe, expect, it, vi } from "vitest";
import pkg from "../../package.json";
import conf from "../../src-tauri/tauri.conf.json";
import { readinessItems, MIN_FREE_BYTES, type Facts, type Handlers } from "./checks";
import type { LinkStatus } from "../pages/chords/useFlLink";

const on: Handlers = {
  signIn: vi.fn(),
  chooseFolder: vi.fn(),
  retryServer: vi.fn(),
  installStems: vi.fn(),
  installChords: vi.fn(),
  installFl: vi.fn(),
  setupFl: vi.fn(),
  openLink: vi.fn(),
  recheckFl: vi.fn(),
  chooseFl: vi.fn(),
};
const feature = (installed: boolean, supported = true) => ({ installed, supported, runtime: installed, model: installed, platform: "windows" });
const fl = (patch: Partial<LinkStatus>): LinkStatus => ({
  portReady: true,
  portError: null,
  fl: null,
  seenAgo: null,
  lastRun: null,
  shortcut: "",
  shortcutError: null,
  scriptInstalled: true,
  scriptUpToDate: true,
  menuProblem: null,
  chordChannel: "",
  flFound: true,
  needsLoopMidi: false,
  ...patch,
});
const all: Facts = {
  session: { authenticated: true, isOwner: false, role: "customer", credits: 0, email: "user@example.invalid" },
  settings: { cacheLimitGb: 8 } as Facts["settings"],
  stats: { freeBytes: MIN_FREE_BYTES * 5, cacheBytes: 0, vaultPath: "/music/R9 CLOUD" } as Facts["stats"],
  server: "ok",
  stems: feature(true),
  chords: feature(true),
  fl: fl({}),
};
const byId = (f: Facts) => Object.fromEntries(readinessItems(f, on).map((i) => [i.id, i]));

describe("readiness", () => {
  it("is all ready when everything is in place", () => {
    expect(readinessItems(all, on).every((i) => i.state === "ready")).toBe(true);
  });

  it("shows checks still running instead of guessing", () => {
    expect(readinessItems({}, on).every((i) => i.state === "checking")).toBe(true);
  });

  it("asks for sign-in, a roomier drive and the server when they are missing", () => {
    const items = byId({ ...all, session: { ...all.session!, authenticated: false }, stats: { ...all.stats!, freeBytes: 1024 }, server: "offline" });
    expect(items.account!.state).toBe("attention");
    expect(items.account!.actions[0]!.run).toBe(on.signIn);
    expect(items.storage!.state).toBe("attention");
    expect(items.server!.actions[0]!.run).toBe(on.retryServer);
  });

  it("keeps AI models optional and hides them where they cannot run", () => {
    const items = byId({ ...all, stems: feature(false), chords: feature(false, false) });
    expect(items.stems!.state).toBe("optional");
    expect(items.stems!.actions[0]!.run).toBe(on.installStems);
    expect(items.chords!.state).toBe("unsupported");
    expect(items.chords!.actions).toHaveLength(0);
  });

  it("shows download progress while a model installs", () => {
    const items = readinessItems({ ...all, stems: feature(false) }, on, { stems: { progress: 0.4 } });
    const stems = items.find((i) => i.id === "stems")!;
    expect(stems.state).toBe("working");
    expect(stems.progress).toBe(0.4);
    expect(stems.actions).toHaveLength(0);
  });

  it("walks FL Studio through script, then loopMIDI on Windows", () => {
    expect(byId({ ...all, fl: fl({ flFound: false }) }).fl!.state).toBe("optional");
    const script = byId({ ...all, fl: fl({ scriptUpToDate: false, scriptInstalled: false }) }).fl!;
    expect(script.actions[0]!.run).toBe(on.installFl);
    const loop = byId({ ...all, fl: fl({ needsLoopMidi: true }) }).fl!;
    expect(loop.state).toBe("attention");
    expect(loop.actions[0]!.run).toBe(on.setupFl); // one click sets everything up
    loop.actions[1]!.run();
    expect(on.openLink).toHaveBeenCalledWith("loopmidi");
    const working = readinessItems({ ...all, fl: fl({ needsLoopMidi: true }) }, on, { fl: { progress: null } }).find((i) => i.id === "fl")!;
    expect(working.state).toBe("working");
    expect(working.actions).toHaveLength(0);
  });

  it("reports why an install failed", () => {
    const items = readinessItems({ ...all, stems: feature(false) }, on, {}, { stems: "disk full" });
    expect(items.find((i) => i.id === "stems")!.detail).toContain("disk full");
  });
});

it("the app version matches the installer version", () => {
  expect(conf.version).toBe(pkg.version);
  expect(__APP_VERSION__).toBe(pkg.version);
});
