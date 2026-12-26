import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { beforeEach, expect, it, vi } from "vitest";
import type { Workspace } from "../../hooks/useWorkspace";
import { call } from "../../lib/api";
import { t } from "../../lib/i18n";
import type { Query } from "../../lib/types";
import { askFl, resetMatch } from "../../pages/library/matchState";
import { Assistant, AssistantButton } from "./Assistant";
import { clearChat, type ChatFilters } from "./chat";

vi.mock("../../lib/api", async (original) => {
  const real = await original<typeof import("../../lib/api")>();
  const call = vi.fn();
  return { ...real, call, remote: (method: string, path: string, body: unknown) => call("remote_request", { method, path, body }) };
});

const none: ChatFilters = { kind: null, genres: [], types: [], instruments: [], bpmMin: null, bpmMax: null, key: null, text: "" };
const kick = { id: "k1", name: "Tight Kick", pack: "Pack", source: "cloud", bpm: 124, key: null, tags: [], color: "mint" };
let answer: () => Promise<unknown>;
let search: (q: Query) => unknown;
const w = {
  aiChat: true, session: { authenticated: true, userId: "u1" }, selected: undefined, busy: null, preferences: { showDemoSounds: false },
  play: vi.fn(), toggle: vi.fn(), navigate: vi.fn(), searchFor: vi.fn(), setQuery: vi.fn(), favorite: vi.fn(), fail: vi.fn(),
};
const asked = () => vi.mocked(call).mock.calls.filter(([c]) => c === "remote_request").map(([, a]) => (a as { body: { messages: { role: string; content: string }[]; context: object } }).body);

function Host({ over = {} }: { over?: object }) {
  const [open, setOpen] = useState(false);
  const work = { ...w, ...over } as unknown as Workspace;
  return <>
    <AssistantButton w={work} open={open} onToggle={() => setOpen(!open)} />
    <Assistant w={work} open={open} onClose={() => setOpen(false)} delivery={{ prepare: vi.fn(), drag: vi.fn() }} onDetails={vi.fn()} />
  </>;
}
const ask = async (text: string) => userEvent.type(await screen.findByRole("textbox"), `${text}{Enter}`);

beforeEach(() => {
  clearChat();
  resetMatch();
  vi.clearAllMocks();
  answer = async () => ({ reply: "Start here", play: false, searches: [{ title: "Kicks", filters: { ...none, types: ["kick"], text: "tight" } }] });
  search = () => ({ samples: [kick], total: 9 });
  vi.mocked(call).mockImplementation(async (command, args) => {
    if (command === "remote_request") return answer();
    if (command === "library_search") return search((args as { query: Query }).query);
    if (command === "project_match_open") return { status: "open", live: true, restart: false, project: { name: "Secret song", bpm: 124, key: "A minor", modified: 1 } };
    return null;
  });
});

const open = async (over = {}) => {
  await askFl();
  const view = render(<Host over={over} />);
  await userEvent.click(screen.getByRole("button", { name: t("Assistant") }));
  return view;
};

it("answers with sounds from the user's own library, and remembers the conversation", async () => {
  await open();
  await screen.findByText(new RegExp("124 BPM A minor"));
  await ask("a kick please");
  await userEvent.click(await screen.findByRole("button", { name: `${t("Preview")}: Tight Kick` }));
  expect(w.toggle).toHaveBeenCalledWith(kick);
  expect(w.play).not.toHaveBeenCalled();
  expect(asked()[0]!.context).toEqual({ projectBpm: 124, projectKey: "A minor", sound: undefined });
  expect(JSON.stringify(asked())).not.toContain("Secret song");
  await ask("darker");
  await waitFor(() => expect(asked()).toHaveLength(2));
  expect(asked()[1]!.messages.map((m) => m.role)).toEqual(["user", "assistant", "user"]);
  expect(asked()[1]!.messages[1]!.content).toContain("9 found");
});

it("widens a search that finds nothing, says so, and shows the same search in the library", async () => {
  search = (q) => (q.text ? { samples: [], total: 0 } : { samples: [kick], total: 3 });
  await open();
  await ask("tight kick");
  await screen.findByText(t("Nothing matched everything, so the search was widened."));
  expect(vi.mocked(call).mock.calls.filter(([c]) => c === "library_search").every(([, a]) => (a as { query: Query }).query.hideDemo)).toBe(true);
  await userEvent.click(screen.getByRole("button", { name: /\(3\)/ }));
  expect(w.navigate).toHaveBeenCalledWith("library");
  expect(w.setQuery.mock.lastCall![0]({ text: "", offset: 40 })).toMatchObject({ types: ["kick"], text: "", offset: 0 });
});

it("plays the first result only when the answer says the user asked to hear it", async () => {
  const plain = answer;
  answer = async () => ({ ...((await plain()) as object), play: true });
  await open();
  await ask("play me a kick");
  await waitFor(() => expect(w.play).toHaveBeenCalledWith(kick));
});

it("explains a failure and asks the same question again", async () => {
  const works = answer;
  answer = async () => { throw "Too many questions; try again in a minute"; };
  await open();
  await ask("a kick");
  await screen.findByText(t("Too many questions; try again in a minute"));
  answer = works;
  await userEvent.click(screen.getByRole("button", { name: t("Try again") }));
  await screen.findByText("Start here");
  expect(screen.queryByRole("alert")).toBeNull();
  expect(asked()[1]!.messages).toEqual([{ role: "user", content: "a kick" }]);
});

it("stops waiting, gives the question back and ignores the late answer", async () => {
  let finish = (_: unknown) => {};
  answer = () => new Promise((done) => { finish = done; });
  await open();
  await ask("a kick");
  await userEvent.click(await screen.findByRole("button", { name: t("Stop") }));
  expect((screen.getByRole("textbox") as HTMLTextAreaElement).value).toBe("a kick");
  finish({ reply: "Late", play: true, searches: [] });
  await new Promise((done) => setTimeout(done, 20));
  expect(screen.queryByText("Late")).toBeNull();
});

it("is hidden when the server has no assistant, and forgets the conversation for another account", async () => {
  const { rerender } = await open();
  await ask("a kick");
  await screen.findByText("Start here");
  rerender(<Host over={{ session: { authenticated: true, userId: "u2" } }} />);
  await waitFor(() => expect(screen.queryByText("Start here")).toBeNull());

  await userEvent.click(screen.getByRole("button", { name: t("Close") }));
  rerender(<Host over={{ aiChat: false }} />);
  await waitFor(() => expect(screen.queryByRole("button", { name: t("Assistant") })).toBeNull());
});
