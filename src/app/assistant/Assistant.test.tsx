import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";
import type { Workspace } from "../../hooks/useWorkspace";
import { call } from "../../lib/api";
import { t } from "../../lib/i18n";
import type { Query } from "../../lib/types";
import { askFl, resetMatch } from "../../pages/library/matchState";
import { Assistant, AssistantButton } from "./Assistant";
import { clearChat, setOpen, type ChatFilters } from "./chat";

vi.mock("../../lib/api", async (original) => {
  const real = await original<typeof import("../../lib/api")>();
  const call = vi.fn();
  return { ...real, call, remote: (method: string, path: string, body: unknown) => call("remote_request", { method, path, body }) };
});

const none: ChatFilters = { kind: null, genres: [], types: [], instruments: [], bpmMin: null, bpmMax: null, key: null, text: "" };
const kick = { id: "k1", name: "Tight Kick", pack: "Pack", source: "cloud", bpm: 124, key: null, tags: [], color: "mint", favorite: false };
let answer: (body: Body) => Promise<unknown>;
let search: (q: Query) => unknown;
const w = {
  aiChat: true, session: { authenticated: true, userId: "u1" }, selected: undefined, busy: null, preferences: { showDemoSounds: false },
  play: vi.fn(), toggle: vi.fn(), navigate: vi.fn(), searchFor: vi.fn(), setQuery: vi.fn(), favorite: vi.fn(), fail: vi.fn(), notify: vi.fn(),
};
interface Body {
  messages: { role: string; content: string }[];
  context: object;
  protocol?: number;
  skills?: string[];
  toolRounds?: { calls: { name: string }[]; results: { ok: boolean; refs?: string[]; data?: Record<string, unknown> }[] }[];
}
const asked = () => vi.mocked(call).mock.calls.filter(([c, a]) => c === "remote_request" && (a as { path: string }).path === "/v1/ai/chat").map(([, a]) => (a as { body: Body }).body);

/** The first assistant's answer: what a server without protocol 2 sends. */
const firstProtocol = async () => ({ reply: "Start here", play: false, searches: [{ title: "Kicks", filters: { ...none, types: ["kick"], text: "tight" } }] });

function Host({ over = {} }: { over?: object }) {
  const work = { ...w, ...over } as unknown as Workspace;
  return <>
    <AssistantButton w={work} />
    <Assistant w={work} delivery={{ prepare: vi.fn(), drag: vi.fn() }} onDetails={vi.fn()} />
  </>;
}
const ask = async (text: string) => userEvent.type(await screen.findByRole("textbox"), `${text}{Enter}`);

beforeEach(() => {
  setOpen(false);
  clearChat();
  resetMatch();
  vi.clearAllMocks();
  answer = firstProtocol;
  search = () => ({ samples: [kick], total: 9 });
  vi.mocked(call).mockImplementation(async (command, args) => {
    if (command === "remote_request") {
      const a = args as { path: string; body: Body };
      return a.path === "/v1/ai/chat" ? answer(a.body) : { ok: true };
    }
    if (command === "library_search") return search((args as { query: Query }).query);
    if (command === "project_match_open") return { status: "open", live: true, restart: false, project: { name: "Secret song", bpm: 124, key: "A minor", modified: 1 } };
    if (command === "assistant_history_list") return [];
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
  expect(asked()[0]!.protocol).toBe(2);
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
  answer = async () => ({ ...((await firstProtocol()) as object), play: true });
  await open();
  await ask("play me a kick");
  await waitFor(() => expect(w.play).toHaveBeenCalledWith(kick));
});

it("explains a failure and asks the same question again", async () => {
  answer = async () => { throw "Too many questions; try again in a minute"; };
  await open();
  await ask("a kick");
  await screen.findByText(t("Too many questions; try again in a minute"));
  answer = firstProtocol;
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

it("runs the skills the server asks for, sends their results back and draws the card from them", async () => {
  answer = async (body) => {
    if (!body.toolRounds?.length) return { skills: [{ name: "key_info", args: { key: "A minor" }, effect: "read" }] };
    const ref = body.toolRounds[0]!.results[0]!.refs![0]!;
    return { say: "A minor is 8A.", blocks: [{ type: "key", ref }], followUps: ["Chords in A minor?"], checked: "ok" };
  };
  await open();
  await ask("which keys mix with A minor");
  await screen.findByText("A minor is 8A.");
  const rounds = asked()[1]!.toolRounds!;
  expect(rounds[0]!.calls[0]!.name).toBe("key_info");
  expect(rounds[0]!.results[0]!.data).toMatchObject({ key: "A minor", camelot: "8A" });
  expect(asked()[0]!.skills).toContain("key_info");
  // The card is the computed result, not the model's words.
  expect(screen.getByRole("img", { name: /Camelot.*8A.*7A, 9A, 8B/ })).toBeTruthy();
  expect(screen.getByText(t("Worked out the key"))).toBeTruthy();
  expect(screen.getByRole("button", { name: /Chords in A minor\?/ })).toBeTruthy();
});

it("does not act until the user presses the button, and only on sounds the skills returned", async () => {
  answer = async (body) => {
    if (!body.toolRounds?.length) return { skills: [{ name: "search_sounds", args: { title: "Kicks", types: ["kick"] }, effect: "read" }] };
    return { say: "Here they are.", blocks: [{ type: "action", label: "Favourite them", call: { name: "favorite", args: { sounds: ["sound:k1", "sound:made-up"] }, effect: "confirm" } }], followUps: [] };
  };
  await open();
  await ask("favourite some kicks");
  await screen.findByText("Here they are.");
  expect(w.favorite).not.toHaveBeenCalled();
  await userEvent.click(screen.getByRole("button", { name: /Favourite them/ }));
  await waitFor(() => expect(w.favorite).toHaveBeenCalledTimes(1));
  expect(w.favorite).toHaveBeenCalledWith(kick);
});

it("says when claims were cut, and rates with no words of the conversation", async () => {
  answer = async () => ({ say: "It is in a key I can show.", blocks: [], followUps: [], checked: "cut" });
  await open();
  await ask("what key is my secret song in");
  await screen.findByText(t("A claim the results did not show was taken out."));
  await userEvent.click(screen.getByRole("button", { name: t("Helpful") }));
  const rated = vi.mocked(call).mock.calls.find(([c, a]) => c === "remote_request" && (a as { path: string }).path === "/v1/ai/chat/feedback");
  expect(rated).toBeTruthy();
  expect(JSON.stringify(rated)).not.toMatch(/secret|key I can show/i);
  expect((rated![1] as { body: object }).body).toEqual({ rating: "up", skills: [], checked: "cut" });
});

/** A server that answers with a web search, then the pages it found. */
function webServer() {
  vi.mocked(call).mockImplementation(async (command, args) => {
    const a = args as { path: string; body: Body & { query?: string } };
    if (command === "remote_request" && a.path === "/v1/ai/web/search") return { query: a.body.query, results: [{ title: "Song key and BPM database", url: "https://songbpm.example/blinding", snippet: "F minor, 171 BPM" }] };
    if (command === "remote_request" && a.path === "/v1/ai/chat") return answer(a.body);
    if (command === "project_match_open") return { status: "closed", live: false, restart: false, project: null };
    if (command === "assistant_history_list") return [];
    return null;
  });
  answer = async (body) => {
    if (!body.toolRounds?.length) return body.skills?.includes("web_search") ? { skills: [{ name: "web_search", args: { query: "Blinding Lights key bpm" }, effect: "read" }] } : { say: "ไม่พบข้อมูลนี้ จึงจะไม่เดา", blocks: [], followUps: [], checked: "ok" };
    const ref = body.toolRounds[0]!.results[0]!.refs![0]!;
    return { say: "เว็บบอกว่า F minor", blocks: [{ type: "sources", ref }], followUps: [], checked: "ok", verified: { ok: true } };
  };
}

it("does not offer the web when the server does not allow it", async () => {
  webServer();
  await open({ aiWeb: false });
  await ask("Blinding Lights key");
  await screen.findByText(/จึงจะไม่เดา/);
  expect(asked()[0]!.skills).not.toContain("web_search");
});

it("searches the web when allowed, lists the real pages it used and shows the second check", async () => {
  webServer();
  await open({ aiWeb: true });
  await ask("Blinding Lights key");
  await screen.findByText(t("Sources"));
  expect(asked()[0]!.skills).toContain("web_search");
  expect(screen.getByText("Song key and BPM database")).toBeTruthy();
  expect(screen.getByText(t("A second AI checked this answer against the sources."))).toBeTruthy();
});
