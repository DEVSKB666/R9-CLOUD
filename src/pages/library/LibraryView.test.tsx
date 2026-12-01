import { beforeEach, expect, it, vi } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { LibraryView } from "./LibraryView";
import type { Workspace } from "../../hooks/useWorkspace";
import type { Sample } from "../../lib/types";
import type { Delivery } from "../../app/shell/SoundActions";
import { t } from "../../lib/i18n";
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
