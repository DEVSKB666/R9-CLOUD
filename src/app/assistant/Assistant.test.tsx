import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";
import type { Workspace } from "../../hooks/useWorkspace";
import { call } from "../../lib/api";
import { t } from "../../lib/i18n";
import type { Query } from "../../lib/types";
import { askFl, resetMatch } from "../../pages/library/matchState";
import { Assistant, AssistantButton } from "./Assistant";
import { clearChat, openHistory, setOpen, type ChatFilters } from "./chat";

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
  expect(screen.getByText(t("Work out the key"))).toBeTruthy();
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

type Reply = (args: Record<string, unknown>) => unknown;
/** Answers for Tauri commands and server paths; the rest as in `beforeEach`. */
function answers(by: Record<string, Reply>) {
  const usual = vi.mocked(call).getMockImplementation()!;
  vi.mocked(call).mockImplementation(async (command, args = {}) => {
    const a = args as { path?: string; body?: Record<string, unknown> };
    const reply = command === "remote_request" ? by[a.path!] : by[command];
    return reply ? reply(command === "remote_request" ? a.body! : args) : usual(command, args);
  });
}
const sent = (command: string) => vi.mocked(call).mock.calls.filter(([c]) => c === command).map(([, a]) => a as Record<string, never>);
const want = (name: string, args: Record<string, unknown> = {}, effect = "read") => ({ name, args, effect });
const refsOf = (body: Body) => body.toolRounds!.flatMap((r) => r.results.flatMap((x) => x.refs ?? []));

const PAGE = { title: "Blinding Lights by The Weeknd: key and BPM", url: "https://songbpm.example/blinding", snippet: "F minor, 171 BPM", text: "Blinding Lights by The Weeknd is in F minor at 171 BPM. SECRET PAGE TEXT" };
/** A server that answers with a web search, then the pages it found. */
function webServer() {
  answers({ "/v1/ai/web/search": (b) => ({ query: b.query, queries: [b.query, ...(b.more as string[])], results: [PAGE], summary: "F minor", provider: "tavily" }) });
  answer = async (body) => {
    if (!body.toolRounds?.length) return body.skills?.includes("web_search") ? { skills: [want("web_search", { query: "Blinding Lights key bpm", more: ["คีย์เพลง Blinding Lights"], read: 1 })] } : { say: "ไม่พบข้อมูลนี้ จึงจะไม่เดา", blocks: [], followUps: [], checked: "ok" };
    return { say: "เว็บบอกว่า F minor", blocks: [{ type: "sources", refs: refsOf(body).filter((r) => r.startsWith("page:")) }], followUps: [], checked: "ok", verified: { ok: true } };
  };
}

it("does not offer the web when the server does not allow it", async () => {
  webServer();
  await open({ aiWeb: false });
  await ask("Blinding Lights key");
  await screen.findByText(/จึงจะไม่เดา/);
  expect(asked()[0]!.skills).not.toContain("web_search");
});

it("searches the web in several wordings, lists the pages it read and keeps their text out of the history", async () => {
  webServer();
  await open({ aiWeb: true });
  await ask("Blinding Lights key");
  await screen.findByText(`${t("Sources")} (1)`);
  expect(asked()[0]!.skills).toContain("web_search");
  expect(sent("remote_request").find((a) => a.path === "/v1/ai/web/search")!.body).toEqual({ query: "Blinding Lights key bpm", more: ["คีย์เพลง Blinding Lights"], read: 1, fresh: false });
  expect(asked()[1]!.toolRounds![0]!.results[0]!.data).toMatchObject({ summary: "F minor", pages: [{ url: PAGE.url, text: PAGE.text }] });
  expect(screen.getByText(PAGE.title)).toBeTruthy();
  expect(screen.getByText(new RegExp(t("read in full")))).toBeTruthy();
  expect(screen.getByText(t("A second AI checked this answer against the sources."))).toBeTruthy();
  const saved = JSON.stringify(sent("assistant_history_save"));
  expect(saved).toContain(PAGE.url);
  expect(saved).not.toContain("SECRET PAGE TEXT");
});

it("shows each step from the moment it starts, and folds them away with the answer", async () => {
  let found = (_: unknown) => {};
  answers({ "/v1/ai/web/search": () => new Promise((done) => { found = done; }) });
  answer = async (body) => (body.toolRounds?.length ? { say: "พบแล้ว", blocks: [], followUps: [] } : { skills: [want("web_search", { query: "ดาวหาง" }), want("key_info", { key: "A minor" })] });
  await open({ aiWeb: true });
  await ask("comet");
  // The quick skill is done while the slow one still runs: they do not wait for each other.
  const slow = (await screen.findByText("ดาวหาง")).closest("li")!;
  await waitFor(() => expect(screen.getByText("A minor").closest("li")!.className).toBe("is-ok"));
  expect(slow.className).toBe("is-running");
  expect(screen.getByRole("status").textContent).toContain(t("Looking it up"));
  found({ query: "ดาวหาง", results: [] });
  await screen.findByText("พบแล้ว");
  expect(screen.getByText(`${t("What the assistant did")} (2)`).closest("details")!.open).toBe(false);
  expect(asked()[1]!.toolRounds![0]!.results.map((r) => r.ok)).toEqual([true, true]);
});

const SONG = { ref: "song:7", id: 7, title: "Blinding Lights", artist: "The Weeknd", cover: "https://cdn.example/c.jpg" };
const songs = { music_find_song: () => ({ songs: [SONG] }), music_song: () => ({ ...SONG, bpm: 171 }) };

it("compares a song's key across sources that do not copy each other, and shows who says what", async () => {
  const copies = ["tunebat.com", "songbpm.com"].map((site) => ({ title: "Key & BPM for Blinding Lights by The Weeknd", url: `https://${site}/x`, text: "C♯/D♭ Major, 171 BPM" }));
  answers({
    ...songs,
    music_analyze_preview: () => ({ bpm: 171.2, key: "F minor", keySecond: "C# major", keyConfidence: 0.8 }),
    "/v1/ai/web/search": () => ({ query: "q", results: [...copies, { title: "Blinding Lights - Wikipedia", url: "https://en.wikipedia.org/wiki/Blinding_Lights", text: "a song by the Weeknd, written in the key of F minor with a tempo of 171 beats per minute" }] }),
  });
  answer = async (body) => {
    const rounds = body.toolRounds!.length;
    if (rounds === 0) return { skills: [want("find_song", { query: "Blinding Lights" })] };
    if (rounds === 1) return { skills: [want("song_key", { song: "song:7" })] };
    return { say: "คีย์ F minor", blocks: [{ type: "songkey", ref: refsOf(body).find((r) => r.startsWith("songkey:")) }], followUps: [], checked: "ok" };
  };
  await open({ aiWeb: true });
  await ask("Blinding Lights key");
  await screen.findByText(t("Key and BPM, compared"));
  const data = asked()[2]!.toolRounds![1]!.results[0]!.data!;
  expect(data).toMatchObject({ key: { key: "F minor", camelot: "4A", sure: "high", others: [{ key: "Db major", by: ["tunebat.com", "songbpm.com"] }] }, bpm: { bpm: 171, sure: "high" }, deezerBpm: 171 });
  expect(screen.getAllByText(t("Sources agree"))).toHaveLength(2);
  const row = (name: string) => screen.getByRole("row", { name: new RegExp(name.replace(".", "\\.")) }).textContent;
  expect(row("wikipedia.org")).toContain("F minor");
  expect(row("tunebat.com")).toContain("Db major");
  expect(screen.getAllByLabelText(t("says otherwise"))).toHaveLength(2);
});

it("still answers about a key without the web or a preview, and says what is missing", async () => {
  answers({ ...songs, music_analyze_preview: () => { throw new Error("This song has no preview"); } });
  answer = async (body) => (["find_song", "song_key"][body.toolRounds!.length] ? { skills: [want(["find_song", "song_key"][body.toolRounds!.length]!, { query: "x", song: "song:7" })] } : { say: "ยังไม่พบคีย์", blocks: [], followUps: [] });
  await open();
  await ask("key?");
  await screen.findByText("ยังไม่พบคีย์");
  const data = asked()[2]!.toolRounds![1]!.results[0]!.data!;
  expect(data).toMatchObject({ key: "no source states a key", bpm: { bpm: 171, sure: "low" }, measuredHere: null });
  expect(JSON.stringify(data.notes)).toMatch(/no preview.*web search is off/);
});

it("works numbers out instead of leaving them to the model", async () => {
  answer = async (body) => (body.toolRounds?.length ? { say: "ได้ผลแล้ว", blocks: refsOf(body).map((ref) => ({ type: ref.split(":")[0], ref })), followUps: [] } : { skills: [want("calculate", { expression: "60000 / 128" }), want("convert_units", { value: 1, from: "ไร่", to: "ตารางเมตร" }), want("note_info", { hz: 50 }), want("calculate", { expression: "2 / 0" })] });
  await open();
  await ask("sums");
  await screen.findByText("= 468.75");
  expect(screen.getByText("= 1,600 ตารางเมตร")).toBeTruthy();
  expect(screen.getByRole("img", { name: "G1" })).toBeTruthy();
  const results = asked()[1]!.toolRounds![0]!.results as { ok: boolean; error?: string }[];
  expect(results.map((r) => r.ok)).toEqual([true, true, true, false]);
  expect(results[3]!.error).toBe("Cannot divide by zero");
});

it("really opens pages, plays sounds and shows searches when asked to", async () => {
  answer = async (body) => {
    const refs = refsOf(body);
    if (body.toolRounds!.length === 0) return { skills: [want("search_sounds", { title: "Kicks", types: ["kick"] })] };
    if (body.toolRounds!.length === 1) return { skills: [want("play", { item: refs.find((r) => r.startsWith("sound:")) }, "show"), want("show_in_library", { search: refs.find((r) => r.startsWith("search:")) }, "show"), want("open_page", { page: "stems" }, "show"), want("play", { item: "sound:made-up" }, "show")] };
    return { say: "เปิดให้แล้ว", blocks: [], followUps: [] };
  };
  await open();
  await ask("play a kick");
  await screen.findByText("เปิดให้แล้ว");
  expect(w.play).toHaveBeenCalledTimes(1);
  expect(w.play).toHaveBeenCalledWith(kick);
  expect(w.navigate.mock.calls).toEqual([["library"], ["stems"]]);
  expect(asked()[2]!.toolRounds![1]!.results.map((r) => r.ok)).toEqual([true, true, true, false]);
});

const PNG = "data:image/png;base64,iVBORw0KGgo=";
it("makes a picture only when asked to, keeps it on this computer and saves it where the user chooses", async () => {
  answers({ "/v1/ai/image": () => ({ prompt: "a sea", images: [{ src: PNG }], model: "m" }), assistant_picture_save: () => "/Users/me/sea.png" });
  answer = async () => ({ say: "กดปุ่มเพื่อสร้างรูป", blocks: [{ type: "action", label: "สร้างปก", call: want("make_image", { prompt: "a calm sea", size: "1024x1024" }, "confirm") }], followUps: [] });
  await open({ aiImages: true });
  await ask("cover art");
  const button = await screen.findByRole("button", { name: "สร้างปก" });
  expect(sent("remote_request").some((a) => a.path === "/v1/ai/image")).toBe(false);
  await userEvent.click(button);
  const image = (await screen.findByRole("img", { name: "a calm sea" })) as HTMLImageElement;
  expect(image.src).toBe(PNG);
  const [kept] = sent("assistant_picture_keep") as unknown as { account: string; name: string; src: string }[];
  const saved = sent("assistant_history_save").at(-1) as unknown as { conversation: { id: string } };
  expect(kept).toMatchObject({ account: "u1", src: PNG });
  expect(kept!.name.startsWith(`${saved.conversation.id}-`)).toBe(true);
  expect(JSON.stringify(saved)).toContain(kept!.name);
  expect(JSON.stringify(saved)).not.toContain("base64");
  await userEvent.click(screen.getByRole("button", { name: t("Save picture") }));
  await waitFor(() => expect(w.notify).toHaveBeenCalledWith(t("Picture saved")));
  expect(screen.getByRole("button", { name: t("Make another one") })).toBeTruthy();
});

it("opens an old conversation with its steps, sources and pictures", async () => {
  answers({
    assistant_history_open: () => ({
      id: "c1", sounds: [], items: [["web:1", { query: "old", pages: [{ ref: "page:1.1", title: "An old page", url: "https://old.example/a", snippet: "" }] }]],
      turns: [{ question: "q", steps: [{ name: "web_search", state: "ok", detail: "old" }], answer: { text: "คำตอบเก่า", found: [], followUps: [], blocks: [{ type: "sources", ref: "web:1" }, { type: "action", call: want("make_image", { prompt: "p" }, "confirm"), outcome: { status: "done", note: "ok", pictures: ["c1-1", "c1-2"] } }] } }],
    }),
    assistant_picture_open: (a) => { if (a.name === "c1-2") throw new Error("This picture is no longer on this computer"); return PNG; },
  });
  await open();
  await openHistory("c1");
  await screen.findByText("คำตอบเก่า");
  expect(screen.getByText("An old page")).toBeTruthy();
  expect(screen.getByText(`${t("What the assistant did")} (1)`)).toBeTruthy();
  expect(((await screen.findByRole("img", { name: "p" })) as HTMLImageElement).src).toBe(PNG);
  expect(await screen.findByText(t("This picture is no longer on this computer"))).toBeTruthy();
});

it("asks before deleting the whole history", async () => {
  answers({ assistant_history_list: () => [{ id: "c1", title: "Old question", updated: 1_798_700_000_000, turns: 2 }] });
  await open();
  await userEvent.click(screen.getByRole("button", { name: t("History") }));
  await screen.findByText("Old question");
  await userEvent.click(screen.getByRole("button", { name: t("Delete all") }));
  expect(sent("assistant_history_clear")).toHaveLength(0);
  await userEvent.click(screen.getByRole("button", { name: t("Cancel") }));
  expect(screen.queryByRole("alertdialog")).toBeNull();
  await userEvent.click(screen.getByRole("button", { name: t("Delete all") }));
  await userEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: t("Delete all") }));
  await waitFor(() => expect(sent("assistant_history_clear")).toEqual([{ account: "u1" }]));
});

it("tries again from the results it already has, then from nothing", async () => {
  let up = false;
  answer = async (body) => {
    if (!body.toolRounds!.length) return { skills: [want("key_info", { key: "A minor" })] };
    if (!up) throw new Error("The model returned an answer the server cannot use");
    return { say: "8A", blocks: [], followUps: [] };
  };
  await open();
  await ask("key");
  await userEvent.click(await screen.findByRole("button", { name: t("Try again") }));
  await screen.findByRole("alert");
  expect(asked().map((b) => b.toolRounds!.length)).toEqual([0, 1, 1]);
  up = true;
  await userEvent.click(screen.getByRole("button", { name: t("Try again") }));
  await screen.findByText("8A");
  expect(asked().map((b) => b.toolRounds!.length)).toEqual([0, 1, 1, 0, 1]);
});

it("tells a follow-up what was shown before, without the names of the user's own files", async () => {
  search = () => ({ samples: [kick, { ...kick, id: "own1", name: "My secret take", source: "local" }], total: 2 });
  answers(songs);
  answer = async (body) => {
    if (body.messages.length > 1) return { say: "ได้เลย", blocks: [], followUps: [] };
    return body.toolRounds?.length ? { say: "นี่ครับ", blocks: refsOf(body).filter((r) => /^(search|songs):/.test(r)).map((ref) => ({ type: ref.split(":")[0] === "songs" ? "songs" : "sounds", ref })), followUps: [] } : { skills: [want("find_song", { query: "Blinding Lights" }), want("search_sounds", { title: "Kicks", types: ["kick"] })] };
  };
  await open();
  await ask("songs and kicks");
  await screen.findByText("นี่ครับ");
  await ask("download it");
  await screen.findByText("ได้เลย");
  const { earlier } = asked().at(-1)!.context as { earlier: string[] };
  expect(asked()[0]!.context).not.toHaveProperty("earlier", expect.anything());
  expect(earlier).toEqual(expect.arrayContaining(["song:7 = Blinding Lights, The Weeknd", "sound:k1 = Tight Kick", "sound:own1 = a sound of their own"]));
  expect(JSON.stringify(asked())).not.toContain("My secret take");
});

it("draws lists as lists and the whole answer for screen readers", async () => {
  answer = async () => ({ say: "ทำตามนี้\n1. เปิดหน้า Stems\n2. เลือกไฟล์\n- ใช้ WAV จะดีที่สุด", blocks: [], followUps: [] });
  await open();
  await ask("how");
  const items = await screen.findAllByRole("listitem");
  expect(items.map((li) => li.textContent)).toEqual(["เปิดหน้า Stems", "เลือกไฟล์", "ใช้ WAV จะดีที่สุด"]);
});
