import { useState } from "react";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { CatalogFilters } from "./CatalogFilters";
import type { Workspace } from "../../hooks/useWorkspace";
import type { Query } from "../../lib/types";
import { t } from "../../lib/i18n";
vi.mock("../../lib/api", () => ({
  call: vi
    .fn()
    .mockResolvedValue({
      instruments: ["Drums", "Keys"],
      genres: ["House"],
      tags: ["warm"],
    }),
}));
function Harness() {
  const [query, setQuery] = useState<Query>({
    text: "retro",
    offset: 100,
    limit: 100,
  });
  return (
    <>
      <CatalogFilters
        w={
          {
            query,
            setQuery,
            stats: { samples: 2 },
            preferences: { showDemoSounds: false },
          } as Workspace
        }
      />
      <output data-testid="query">{JSON.stringify(query)}</output>
    </>
  );
}
it("combines key center, quality and exact BPM, and clears just one chip", async () => {
  render(<Harness />);
  const u = userEvent.setup();
  await u.click(screen.getByRole("button", { name: t("Key") }));
  const dialog = await screen.findByRole("dialog", { name: t("Key") });
  await u.click(within(dialog).getByRole("button", { name: "C#" }));
  await u.click(within(dialog).getByRole("button", { name: t("minor") }));
  await u.click(within(dialog).getByRole("button", { name: t("Close") }));
  await u.click(screen.getByRole("button", { name: t("BPM") }));
  await u.click(screen.getByRole("button", { name: "128" }));
  await u.click(
    within(screen.getByRole("dialog")).getByRole("button", {
      name: t("Close"),
    }),
  );
  let q = JSON.parse(screen.getByTestId("query").textContent!);
  expect(q).toMatchObject({
    text: "retro",
    offset: 0,
    keyRoot: "C#",
    keyMode: "minor",
    bpmMin: 128,
    bpmMax: 128,
  });
  await u.click(
    screen.getByRole("button", { name: `${t("Remove filter")}: 128–128 BPM` }),
  );
  q = JSON.parse(screen.getByTestId("query").textContent!);
  expect(q.keyRoot).toBe("C#");
  expect(q.bpmMin).toBeUndefined();
});
it("filters downloaded sounds and actual catalog tags without requesting originals", async () => {
  render(<Harness />);
  const u = userEvent.setup();
  await u.click(screen.getByRole("button", { name: t("Downloaded") }));
  await u.click(await screen.findByRole("button", { name: "warm" }));
  expect(JSON.parse(screen.getByTestId("query").textContent!)).toMatchObject({
    downloaded: true,
    tag: "warm",
    offset: 0,
  });
});
