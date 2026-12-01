import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { AdminCatalog } from "./AdminCatalog";
import { remote } from "../../lib/api";
import { t } from "../../lib/i18n";
vi.mock("../../lib/api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../lib/api")>()),
  remote: vi.fn(),
  call: vi.fn(),
  isUiPreview: false,
}));
const asset = {
  id: "a".repeat(64),
  assetKind: "sample",
  name: "Owner kick",
  filename: "kick.wav",
  pack: "Night",
  packId: "pack",
  genre: "House",
  instrument: "Drums",
  kind: "One-shot",
  tags: ["warm"],
  categoryIds: [],
  coverAssetId: null,
  overriddenFields: ["name"],
  bpm: 136,
  key: "C minor",
};
function setup() {
  vi.mocked(remote).mockImplementation(async (method, path) => {
    if (method === "GET") {
      if (path.startsWith("/v1/admin/assets?"))
        return { assets: [asset], total: 1 } as never;
      if (path === "/v1/admin/categories")
        return {
          categories: [{ id: "house", name: "Thai House", parentId: null }],
        } as never;
      if (path.includes("cover-candidates")) return { candidates: [] } as never;
    }
    return {} as never;
  });
}
it("edits only changed metadata and leaves original identity out of the request", async () => {
  setup();
  const notify = vi.fn();
  render(<AdminCatalog notify={notify} />);
  const user = userEvent.setup();
  await user.click(await screen.findByRole("button", { name: t("Edit") }));
  const genre = screen.getByRole("textbox", { name: t("Genre") });
  await user.clear(genre);
  await user.type(genre, "Techno");
  await user.click(screen.getByRole("checkbox", { name: "Thai House" }));
  await user.click(screen.getByRole("button", { name: t("Save changes") }));
  await waitFor(() =>
    expect(remote).toHaveBeenCalledWith(
      "PATCH",
      `/v1/admin/assets/${asset.id}/metadata`,
      {
        patch: { genre: "Techno", categoryIds: ["house"] },
        resetFields: [],
        reason: "Owner edited asset metadata",
      },
    ),
  );
  expect(remote).not.toHaveBeenCalledWith(
    "PUT",
    expect.any(String),
    expect.objectContaining({ filename: expect.anything() }),
  );
});
it("can reset a manual field without sending its displayed value back as an override", async () => {
  setup();
  render(<AdminCatalog notify={vi.fn()} />);
  const user = userEvent.setup();
  await user.click(await screen.findByRole("button", { name: t("Edit") }));
  await user.click(
    screen.getByRole("button", {
      name: `${t("Reset automatic")}: ${t("Name")}`,
    }),
  );
  expect(
    (screen.getByRole("textbox", { name: t("Name") }) as HTMLInputElement)
      .disabled,
  ).toBe(true);
  await user.click(screen.getByRole("button", { name: t("Save changes") }));
  await waitFor(() =>
    expect(remote).toHaveBeenCalledWith(
      "PATCH",
      `/v1/admin/assets/${asset.id}/metadata`,
      {
        patch: {},
        resetFields: ["name"],
        reason: "Owner edited asset metadata",
      },
    ),
  );
});

it("shows classification evidence and an archive path without claiming producer attribution", async () => {
  vi.mocked(remote).mockImplementation(async (method, path) => {
    if (method === "GET" && path.startsWith("/v1/admin/assets?"))
      return {
        assets: [
          {
            ...asset,
            classification: {
              genre: {
                value: null,
                status: "conflicting",
                evidence: ["House", "Trap"],
              },
              instrument: {
                value: "Drums",
                status: "metadata",
                evidence: ["kick.wav"],
              },
              needsReview: true,
            },
            archiveProvenance: {
              entryPath: "Bundle/Producer A/AS Past 1/Drums/kick.wav",
              packFolder: {
                folder: "Bundle/Producer A/AS Past 1",
                name: "AS Past 1",
                needsReview: true,
              },
            },
          },
        ],
        total: 1,
      } as never;
    if (path === "/v1/admin/categories") return { categories: [] } as never;
    if (path.includes("cover-candidates")) return { candidates: [] } as never;
    return {} as never;
  });
  render(<AdminCatalog notify={vi.fn()} />);
  const user = userEvent.setup();
  await screen.findByRole("button", { name: t("Edit") });
  await user.click(screen.getByRole("button", { name: t("Needs review") }));
  await waitFor(() =>
    expect(remote).toHaveBeenCalledWith(
      "GET",
      expect.stringContaining("review=true"),
    ),
  );
  await user.click(await screen.findByRole("button", { name: t("Edit") }));
  expect(
    screen.getByRole("heading", { name: t("Classification evidence") }),
  ).toBeTruthy();
  expect(
    screen.getByText("Bundle/Producer A/AS Past 1/Drums/kick.wav"),
  ).toBeTruthy();
  expect(
    screen.getByText(
      t(
        "Folder boundaries need review. Producer attribution is not assigned automatically.",
      ),
    ),
  ).toBeTruthy();
});
