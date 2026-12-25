import { beforeEach, expect, it, vi } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { LibraryView } from "./LibraryView";
import type { Workspace } from "../../hooks/useWorkspace";
import type { Sample } from "../../lib/types";
import type { Delivery } from "../../app/shell/SoundActions";
import { t } from "../../lib/i18n";
import { call } from "../../lib/api";
import { cardColumns } from "./views";
vi.mock("../../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/api")>();
  return {
    ...actual,
    call: vi.fn().mockResolvedValue({
      playing: false,
      looping: false,
      position: 0,
      duration: 0,
      volume: 0.75,
      sampleId: "",
      error: null,
    }),
  };
});
const samples: Sample[] = Array.from({ length: 100 }, (_, i) => ({
  id: i.toString(16).padStart(64, "0"),
  name: `Fixture ${i}`,
  filename: `fixture_${i}.wav`,
  pack: "Test pack",
  packId: "pack",
  instrument: "Drums",
  genre: "House",
  kind: "Loop",
  bpm: 128,
  key: "C minor",
  duration: 4,
  sampleRate: 48000,
  channels: 2,
  bytes: 1000,
  tags: [],
  waveform: Array(160).fill(0.5),
  features: [],
  favorite: false,
  source: "cloud",
  localAvailable: false,
  ready: false,
  color: "rose",
  cloudState: "online",
  createdAt: i,
}));
function workspace() {
  return {
    samples,
    packs: [],
    total: 100,
    query: { text: "", offset: 0, limit: 100 },
    search: "",
    page: "library",
    stats: { samples: 100 },
    preferences: { density: "comfortable", textScale: 100 },
    selected: null,
    busy: "",
    loading: false,
    error: "",
    setSelected: vi.fn(),
    setQuery: vi.fn(),
    navigate: vi.fn(),
    refresh: vi.fn(),
    reset: vi.fn(),
    searchFor: vi.fn(),
    setPack: vi.fn(),
    openPack: vi.fn(),
    choose: vi.fn(),
    play: vi.fn(),
    toggle: vi.fn(),
    favorite: vi.fn(),
    sync: vi.fn(),
    fail: vi.fn(),
  } as unknown as Workspace;
}
function delivery() {
  return {
    transfers: {},
    preparing: "",
    prepare: vi.fn().mockResolvedValue(undefined),
    drag: vi.fn().mockResolvedValue(undefined),
  } as Delivery;
}
beforeEach(() => {
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockImplementation(
    function (this: HTMLElement) {
      return this.classList.contains("virtual-row") ? 68 : 340;
    },
  );
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockImplementation(
    function (this: HTMLElement) {
      return this.classList.contains("sample-scroll")
        ? 340
        : this.classList.contains("virtual-row")
          ? 68
          : 0;
    },
  );
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(760);
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(
    function (this: HTMLElement) {
      return new DOMRect(
        0,
        0,
        760,
        this.classList.contains("sample-scroll") ? 340 : 68,
      );
    },
  );
  Object.defineProperty(HTMLElement.prototype, "scrollTo", {
    configurable: true,
    writable: true,
    value: function (this: HTMLElement, options: ScrollToOptions) {
      this.scrollTop = options.top ?? 0;
      queueMicrotask(() => this.dispatchEvent(new Event("scroll")));
    },
  });
});
it("mounts only the visible range of a 100-result page while preserving the total row count", async () => {
  render(
    <LibraryView w={workspace()} delivery={delivery()} onDetails={vi.fn()} />,
  );
  await waitFor(() =>
    expect(screen.getAllByRole("row").length).toBeGreaterThan(4),
  );
  expect(screen.getAllByRole("row").length).toBeLessThan(25);
  expect(screen.getByRole("table").getAttribute("aria-rowcount")).toBe("101");
  expect(screen.queryByText("Fixture 99")).toBeNull();
});
it("prepares the original from a focused drag handle with Enter without starting native drag", async () => {
  const d = delivery();
  render(<LibraryView w={workspace()} delivery={d} onDetails={vi.fn()} />);
  const button = await screen.findByRole("button", {
    name: `${t("Drag into your DAW")}: Fixture 0`,
  });
  button.focus();
  await userEvent.keyboard("{Enter}");
  expect(d.prepare).toHaveBeenCalledWith(samples[0]);
  expect(d.drag).not.toHaveBeenCalled();
});

it("shows pending waveform and unknown duration for metadata-only cloud sounds", async () => {
  const w = workspace();
  w.samples = [
    { ...samples[0], waveform: [], duration: 0, analysisState: "pending" },
    ...samples.slice(1),
  ];
  render(<LibraryView w={w} delivery={delivery()} onDetails={vi.fn()} />);
  const select = (await screen.findByText("Fixture 0")).closest(
    "button",
  ) as HTMLElement;
  const row = select.closest('[role="row"]') as HTMLElement;
  expect(within(row).getByText(t("Preparing waveform"))).toBeTruthy();
  expect(within(row).getByText("—")).toBeTruthy();
  expect(row.querySelector(".waveform")).toBeNull();
});

it("opens the pack using its stable ID from a sample row",async()=>{
 const w=workspace();render(<LibraryView w={w} delivery={delivery()} onDetails={vi.fn()}/>);
 const links=await screen.findAllByRole("button",{name:/Test pack/});await userEvent.click(links[0]);
 expect(w.openPack).toHaveBeenCalledWith("pack");expect(w.play).not.toHaveBeenCalled();
});

it("navigates real nested folder paths without filtering unrelated tags", async()=>{
 const w=workspace();w.pack="pack";w.packs=[{id:"pack",name:"Bright day",count:100,color:"mint",genre:"House",folders:["Drums/Kicks","Drums/Hats","Vocals"]}];
 render(<LibraryView w={w} delivery={delivery()} onDetails={vi.fn()}/>);
 const tabs=screen.getByRole("group",{name:t("Pack folders")});
 await userEvent.click(within(tabs).getByRole("button",{name:"Drums"}));
 const update=vi.mocked(w.setQuery).mock.calls.at(-1)![0] as (q:typeof w.query)=>typeof w.query;
 expect(update(w.query)).toEqual(expect.objectContaining({folderPath:"Drums",offset:0}));
 await userEvent.click(within(tabs).getByRole("button",{name:"Kicks"}));
 expect((vi.mocked(w.setQuery).mock.calls.at(-1)![0] as typeof update)(w.query).folderPath).toBe("Drums/Kicks");
 expect(within(tabs).getByRole("button",{name:t("All")})).toBeTruthy();
});

const inView = (sampleView: string, extra: object = {}) => {
  const w = workspace();
  Object.assign(w, { preferences: { density: "comfortable", textScale: 100, sampleView }, ...extra });
  return w;
};

it("windows the gallery by lines of cards and moves through it in two directions", async () => {
  const w = inView("gallery");
  render(<LibraryView w={w} delivery={delivery()} onDetails={vi.fn()} />);
  const first = (await screen.findByText("Fixture 0")).closest("button") as HTMLElement;
  expect(cardColumns(760)).toBe(3);
  expect(screen.queryByRole("table")).toBeNull();
  const cards = screen.getAllByRole("listitem");
  expect(cards.length % 3).toBe(0);
  expect(cards.length).toBeLessThan(40);
  first.focus();
  await userEvent.keyboard("{ArrowRight}");
  expect(w.setSelected).toHaveBeenLastCalledWith(samples[1]);
  first.focus();
  await userEvent.keyboard("{ArrowDown}");
  expect(w.setSelected).toHaveBeenLastCalledWith(samples[3]);
  vi.mocked(w.setSelected).mockClear();
  first.focus();
  await userEvent.keyboard("{ArrowUp}");
  expect(w.setSelected).not.toHaveBeenCalled();
});

it("saves the chosen view with the other preferences", async () => {
  const w = inView("list");
  render(<LibraryView w={w} delivery={delivery()} onDetails={vi.fn()} />);
  const changed = vi.fn();
  window.addEventListener("r9-preferences", changed);
  await userEvent.click(screen.getByRole("button", { name: t("Compact view") }));
  window.removeEventListener("r9-preferences", changed);
  const settings = { density: "comfortable", textScale: 100, sampleView: "compact" };
  expect(call).toHaveBeenCalledWith("save_settings", { settings });
  expect((changed.mock.calls[0][0] as CustomEvent).detail).toEqual(settings);
});

it("goes back to the old view when the choice cannot be saved", async () => {
  const w = inView("list");
  render(<LibraryView w={w} delivery={delivery()} onDetails={vi.fn()} />);
  const changed = vi.fn();
  window.addEventListener("r9-preferences", changed);
  // The player also polls through call(): only the save fails.
  const working = vi.mocked(call).getMockImplementation()!;
  vi.mocked(call).mockImplementation((command, args) =>
    command === "save_settings" ? Promise.reject(new Error("disk full")) : working(command, args));
  await userEvent.click(screen.getByRole("button", { name: t("Gallery view") }));
  await waitFor(() => expect(w.fail).toHaveBeenCalled());
  vi.mocked(call).mockImplementation(working);
  window.removeEventListener("r9-preferences", changed);
  expect((changed.mock.calls.at(-1)![0] as CustomEvent).detail.sampleView).toBe("list");
});

const pack = (id: string, name: string) => ({ id, name, count: 100, color: "mint", genre: "House", folders: ["Drums/Kicks", "Vocals"] });

it("opens a folder of another pack from the folder tree", async () => {
  const w = inView("folder", { packs: [pack("a", "Bright day"), pack("b", "Night drive")], pack: "a" });
  const props = { delivery: delivery(), onDetails: vi.fn() };
  const { rerender } = render(<LibraryView w={w} {...props} />);
  const tree = screen.getByRole("tree");
  const other = within(tree).getByRole("treeitem", { name: /Night drive/ });
  other.focus();
  await userEvent.keyboard("{ArrowRight}");
  const drums = within(tree).getAllByRole("treeitem", { name: "Drums" });
  await userEvent.click(drums.at(-1)!);
  expect(w.openPack).toHaveBeenCalledWith("b");
  rerender(<LibraryView w={{ ...w, pack: "b" } as Workspace} {...props} />);
  const update = vi.mocked(w.setQuery).mock.calls.at(-1)![0] as (q: typeof w.query) => typeof w.query;
  expect(update(w.query)).toEqual(expect.objectContaining({ folderPath: "Drums", offset: 0 }));
  expect(within(tree).getAllByRole("treeitem", { selected: true }).map((n) => n.textContent)).toEqual(["Drums"]);
});

it("keeps the folder tree in reach when a folder is empty, and leaves it out of favorites", () => {
  const packs = [pack("a", "Bright day")];
  const props = { delivery: delivery(), onDetails: vi.fn() };
  const { unmount } = render(<LibraryView w={inView("folder", { packs, pack: "a", samples: [], total: 0 })} {...props} />);
  expect(screen.getByRole("tree")).toBeTruthy();
  unmount();
  render(<LibraryView w={inView("folder", { packs, page: "favorites" })} {...props} />);
  expect(screen.queryByRole("tree")).toBeNull();
  expect(screen.queryByRole("button", { name: t("Folder view") })).toBeNull();
});

it("filters by instrument from the picture shelf and clears it with a second click", async () => {
  const w = inView("list");
  const props = { delivery: delivery(), onDetails: vi.fn() };
  const { rerender } = render(<LibraryView w={w} {...props} />);
  const last = () => (vi.mocked(w.setQuery).mock.calls.at(-1)![0] as (q: typeof w.query) => typeof w.query)(w.query);
  const tile = () => within(screen.getByRole("group", { name: t("Instruments") })).getByRole("button", { name: new RegExp(t("Drums")) });
  await userEvent.click(tile());
  expect(last()).toEqual(expect.objectContaining({ instrument: "Drums", offset: 0 }));
  rerender(<LibraryView w={{ ...w, query: { ...w.query, instrument: "Drums" } } as Workspace} {...props} />);
  expect(tile().getAttribute("aria-pressed")).toBe("true");
  await userEvent.click(tile());
  expect(last().instrument).toBeUndefined();
});

it("uses the current workspace from rows that were not drawn again", async () => {
  const w = inView("list");
  const props = { delivery: delivery(), onDetails: vi.fn() };
  const { rerender } = render(<LibraryView w={w} {...props} />);
  await screen.findByText("Fixture 0");
  const toggle = vi.fn();
  rerender(<LibraryView w={{ ...w, toggle } as unknown as Workspace} {...props} />);
  await userEvent.click(screen.getByRole("button", { name: `${t("Preview")}: Fixture 0` }));
  expect(toggle).toHaveBeenCalledWith(samples[0]);
  expect(w.toggle).not.toHaveBeenCalled();
});

it("saves only the last of several quick view changes", async () => {
  const w = inView("list");
  render(<LibraryView w={w} delivery={delivery()} onDetails={vi.fn()} />);
  vi.mocked(call).mockClear();
  const click = (name: string) => screen.getByRole("button", { name: t(name) }).click();
  click("Compact view");
  click("Gallery view");
  click("Folder view");
  const saves = () => vi.mocked(call).mock.calls.filter(([command]) => command === "save_settings");
  await waitFor(() => expect(saves().length).toBeGreaterThan(0));
  expect(saves().map(([, args]) => (args as { settings: { sampleView: string } }).settings.sampleView)).toEqual(["folder"]);
});
