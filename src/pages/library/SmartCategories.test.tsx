import { useState } from "react";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import type { Workspace } from "../../hooks/useWorkspace";
import type { Query } from "../../lib/types";

const call = vi.fn();
vi.mock("../../lib/api", () => ({ call: (...a: unknown[]) => call(...a) }));

function smartFor(query: Query) {
  const drums = query.instrument === "Drums";
  return {
    instruments: [], genres: [], tags: [],
    smart: {
      total: drums ? 100 : 300,
      instruments: [
        { value: "Drums", count: 100, types: [{ value: "kick", count: 30 }, { value: "snare", count: 25 }] },
        { value: "FX", count: 40, types: [{ value: "riser", count: 12 }] },
      ],
      genres: [{ value: "Future Bass", count: 50 }],
      chips: drums
        ? [
            ...(query.excludeTypes ?? []).map((v) => ({ value: v, count: 30, state: "exclude" })),
            ...(query.types ?? []).map((v) => ({ value: v, count: 30, state: "include" })),
            { value: "snare", count: 25, state: "" },
            { value: "hi-hat", count: 20, state: "" },
          ]
        : [{ value: "kick", count: 30, state: "" }, { value: "riser", count: 12, state: "" }],
    },
  };
}

function Harness() {
  const [query, setQuery] = useState<Query>({ text: "", offset: 0, limit: 100 });
  return (
    <>
      <CatalogFiltersLazy w={{ query, setQuery, search: "", pack: undefined, page: "library", stats: { samples: 2 }, preferences: { showDemoSounds: true } } as unknown as Workspace} />
      <output data-testid="query">{JSON.stringify(query)}</output>
    </>
  );
}
let CatalogFiltersLazy: typeof import("./CatalogFilters").CatalogFilters;

it("shows instruments with their sound types and a tag cloud that follows the filters", async () => {
  ({ CatalogFilters: CatalogFiltersLazy } = await import("./CatalogFilters"));
  call.mockImplementation((_cmd: string, args: { query: Query }) => Promise.resolve(smartFor(args.query)));
  const user = userEvent.setup();
  render(<Harness />);
  const state = () => JSON.parse(screen.getByTestId("query").textContent!) as Query;

  // Tag cloud for everything: counts shown.
  expect(await screen.findByRole("button", { name: /Kick\s*30/ })).toBeTruthy();
  expect(screen.getByRole("button", { name: /Riser\s*12/ })).toBeTruthy();

  // Instruments menu: parent → sound types with counts. Picking a type sets both.
  await user.click(screen.getByRole("button", { name: /Instruments|เครื่องดนตรี/ }));
  await user.click(await screen.findByRole("button", { name: /Snare\s*25/ }));
  expect(state()).toMatchObject({ instrument: "Drums", types: ["snare"] });

  // The facets are re-queried with the new filters → the cloud changes.
  await waitFor(() => expect(call).toHaveBeenLastCalledWith("library_facets", { query: expect.objectContaining({ instrument: "Drums", types: ["snare"] }) }));
  expect(await screen.findByRole("button", { name: /Hi-hat\s*20/ })).toBeTruthy();

  // Exclude a chip (Splice "−") and include another.
  await user.click(screen.getByRole("button", { name: /(Exclude|ตัดออก) Hi-hat/ }));
  expect(state().excludeTypes).toEqual(["hi-hat"]);
  expect(state().types).toEqual(["snare"]);
});

it("a click on another sound type switches to it, Ctrl-click adds it", async () => {
  ({ CatalogFilters: CatalogFiltersLazy } = await import("./CatalogFilters"));
  call.mockImplementation((_cmd: string, args: { query: Query }) => Promise.resolve({ smart: smartFor(args.query).smart }));
  const user = userEvent.setup();
  render(<Harness />);
  const state = () => JSON.parse(screen.getByTestId("query").textContent!) as Query;
  await user.click(await screen.findByRole("button", { name: /^Kick\s*30/ }));
  expect(state().types).toEqual(["kick"]);
  expect(screen.getByRole("button", { name: /^Kick\s*30/ }).getAttribute("aria-pressed")).toBe("true");
  await user.click(screen.getByRole("button", { name: /^Riser\s*12/ }));
  expect(state().types).toEqual(["riser"]);
  await user.keyboard("{Control>}");
  await user.click(screen.getByRole("button", { name: /^Kick\s*30/ }));
  await user.keyboard("{/Control}");
  expect(state().types).toEqual(["riser", "kick"]);
});

it("another filter menu opens with one click while one is open", async () => {
  ({ CatalogFilters: CatalogFiltersLazy } = await import("./CatalogFilters"));
  call.mockImplementation((_cmd: string, args: { query: Query }) => Promise.resolve({ smart: smartFor(args.query).smart }));
  const user = userEvent.setup({ pointerEventsCheck: 0 });
  render(<Harness />);
  await screen.findByRole("button", { name: /^Kick\s*30/ });
  await user.click(screen.getByRole("button", { name: /^(Instruments|เครื่องดนตรี)$/ }));
  await user.click(screen.getByRole("button", { name: /^(Genres|แนวเพลง)$/ }));
  expect(await screen.findByRole("dialog", { name: /Genres|แนวเพลง/ })).toBeTruthy();
});
