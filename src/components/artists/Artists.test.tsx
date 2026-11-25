import { fireEvent, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";

const remote = vi.fn();
const call = vi.fn();
vi.mock("../../api", async (orig) => ({ ...(await orig<typeof import("../../api")>()), remote: (...a: unknown[]) => remote(...a), call: (...a: unknown[]) => call(...a) }));

const artist = {
  slug: "melodic-bass", name: "Melodic Bass", kind: "inspired", tagline: "Soaring future bass", genres: ["Future Bass"],
  palette: ["#7C6BFF", "#7CF0D6"], heroImage: "", packIds: ["p1"], signatureIds: ["s1"],
  dna: { instruments: { Synth: 6, Drums: 2 }, characters: { bright: 4 }, kinds: { loop: 5 } },
};

it("lists collections and opens a page with signature sounds and Sound DNA", async () => {
  const { ArtistsPage } = await import("./Artists");
  remote.mockImplementation((_m: string, path: string) =>
    Promise.resolve(path === "/v1/artists" ? { artists: [artist] } : artist));
  call.mockResolvedValue([{ id: "s1", name: "Glide Lead", pack: "P", color: "mint", bpm: 150, key: "F minor", waveform: [0.2, 0.8] }]);
  const w = { packs: [{ id: "p1", name: "Bass Pack", count: 10, color: "mint", genre: "Bass" }], toggle: vi.fn(), openPack: vi.fn() } as never;
  render(<ArtistsPage w={w} />);
  fireEvent.click(await screen.findByRole("button", { name: /Melodic Bass/ }));
  expect(await screen.findByText("Glide Lead")).toBeTruthy();
  expect(screen.getByText("150 BPM · F minor")).toBeTruthy();
  expect(screen.getByText("75%")).toBeTruthy(); // Synth 6 of 8
  expect(screen.getAllByText("Bass Pack").length).toBeGreaterThan(0);
  expect(screen.queryByRole("img")).toBeNull(); // inspired pages never show artist photos
});

it("makes safe page addresses from names", async () => {
  const { slugify } = await import("./ArtistAdmin");
  expect(slugify("Melodic Bass Vol. 2!")).toBe("melodic-bass-vol-2");
});
