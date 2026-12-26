import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { beforeEach, expect, it, vi } from "vitest";
import type { Workspace } from "../../hooks/useWorkspace";
import { call } from "../../lib/api";
import { t } from "../../lib/i18n";
import type { Query } from "../../lib/types";
import { ProjectMatch } from "./ProjectMatch";
import { askFl, heardFl, matchQuery, resetMatch, type MatchState } from "./matchState";

vi.mock("../../lib/api", async (original) => ({ ...(await original<typeof import("../../lib/api")>()), call: vi.fn() }));

const open = (bpm: number | null, extra = {}) => ({ status: "open", live: true, restart: false, project: { name: "PROJECT 136", bpm, key: "F minor", modified: 1 }, ...extra });
let fl: unknown;
let query: Query;
let setQuery: (change: (q: Query) => Query) => void;

function Host() {
  const [q, set] = useState<Query>({ text: "", offset: 0 });
  query = q;
  setQuery = set;
  return <ProjectMatch w={{ query: q, setQuery: set, packs: [{ id: "p", name: "Night Pack", color: "blue", count: 9, genre: "", folders: [] }], pack: undefined, setPack: vi.fn(), fail: vi.fn(), preferences: null } as unknown as Workspace} />;
}

beforeEach(() => {
  localStorage.clear();
  resetMatch();
  fl = open(140);
  vi.mocked(call).mockReset().mockImplementation(async (command: string) => {
    if (command === "project_match_open") return fl;
    if (command === "project_match_recent") return [{ name: "Night Drive", bpm: 128, key: "D minor", modified: 1 }];
    if (command === "matching_packs") return [{ id: "p", count: 3 }];
    if (command === "library_facets") return { smart: { genres: [{ value: "House", count: 12 }] } };
    return null;
  });
});

const openPanel = () => userEvent.click(screen.getByRole("button", { name: t("Match my project") }));
const show = () => userEvent.click(screen.getByRole("button", { name: t("Show sounds that fit") }));

it("matches the project open in FL Studio, and follows its tempo", async () => {
  render(<Host />);
  await openPanel();
  await screen.findByText("PROJECT 136");
  expect(screen.getByRole<HTMLInputElement>("spinbutton").value).toBe("140");
  expect(query.matchBpm).toBeUndefined(); // looking changes nothing
  await show();
  expect(query).toMatchObject({ matchBpm: 140, matchRange: 5, matchHalfDouble: true, sort: "match" });
  expect(query.matchKey).toBeUndefined();
  fl = open(150);
  await act(() => askFl());
  await waitFor(() => expect(query.matchBpm).toBe(150));
  // FL closed: the tempo in use stays.
  fl = { status: "closed", project: null, live: false, restart: false };
  await act(() => askFl());
  expect(query.matchBpm).toBe(150);
  await openPanel();
  await userEvent.click(screen.getByRole("button", { name: t("Stop matching") }));
  expect(query.matchBpm).toBeUndefined();
  expect(query.sort).toBeUndefined();
});

it("without FL Studio, a recent project or a typed tempo works", async () => {
  fl = { status: "closed", project: null, live: false, restart: false };
  render(<Host />);
  await openPanel();
  await screen.findByText(t("FL Studio is not open"));
  expect(screen.getByRole<HTMLButtonElement>("button", { name: t("Show sounds that fit") }).disabled).toBe(true);
  await userEvent.click(await screen.findByRole("button", { name: /Night Drive/ }));
  await userEvent.click(screen.getByRole("switch", { name: t("Only keys that mix") }));
  await show();
  expect(query).toMatchObject({ matchBpm: 128, matchKey: "D minor" });
  // A choice by hand is not replaced when FL opens another project.
  fl = open(90);
  await act(() => askFl());
  expect(query.matchBpm).toBe(128);
  await openPanel();
  await userEvent.clear(screen.getByRole("spinbutton"));
  expect(query.matchBpm).toBe(128); // an empty field is not a tempo
  await userEvent.type(screen.getByRole("spinbutton"), "174");
  await waitFor(() => expect(query.matchBpm).toBe(174));
  expect(query.matchKey).toBeUndefined(); // the key was the other project's
});

it("resetting the filters ends the match", async () => {
  render(<Host />);
  await openPanel();
  await screen.findByText("PROJECT 136");
  await show();
  act(() => setQuery(() => ({ text: "", offset: 0 })));
  fl = open(155);
  await act(() => askFl());
  expect(query.matchBpm).toBeUndefined();
});

it("shows and follows FL's tempo as it changes, with no project saved or opened", async () => {
  fl = open(98, { project: { name: "", bpm: 98, key: null, modified: 0 } });
  render(<Host />);
  act(() => heardFl({ bpm: 98, name: "" }));
  const button = screen.getByRole("button", { name: t("Match my project") });
  expect(button.textContent).toContain("98 BPM");
  expect(query.matchBpm).toBeUndefined(); // telling is not filtering
  await openPanel();
  await screen.findByText(t("New project in FL Studio"));
  // Only opening the panel lets the app into FL's folder.
  await askFl();
  expect(vi.mocked(call).mock.calls.filter(([c]) => c === "project_match_open").map(([, a]) => a)).toEqual([{ files: true }, { files: false }]);
  await show();
  expect(query.matchBpm).toBe(98);
  for (const bpm of [99, 100, 101]) act(() => heardFl({ bpm, name: "" }));
  expect(button.textContent).toContain("101 BPM");
  expect(query.matchBpm).toBe(98); // the knob still turns
  await waitFor(() => expect(query.matchBpm).toBe(101));
});

it("a tempo no project has is not searched for", () => {
  const at = (bpm: number | null) => matchQuery({ project: { name: "", bpm, key: null, modified: 0 }, range: 5, halfDouble: true, useKey: true } as MatchState).matchBpm;
  expect([null, 0, 5, 9999, Number.NaN].map(at)).toEqual(Array(5).fill(undefined));
  expect(at(87.5)).toBe(87.5);
});
