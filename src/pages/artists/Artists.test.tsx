import { fireEvent, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";

const remote = vi.fn();
const call = vi.fn();
vi.mock("../../lib/api", async (orig) => ({ ...(await orig<typeof import("../../lib/api")>()), remote: (...a: unknown[]) => remote(...a), call: (...a: unknown[]) => call(...a) }));

const artist = {
  slug: "melodic-bass", name: "Melodic Bass", kind: "inspired", tagline: "Soaring future bass", genres: ["Future Bass"],
  palette: ["#7C6BFF", "#7CF0D6"], heroImage: "", packIds: ["p1"], signatureIds: ["s1"],
  dna: { instruments: { Synth: 6, Drums: 2, Bass: 0 }, characters: { bright: 4 }, kinds: { loop: 5 } },
};

it("lists collections and opens a page with signature sounds and Sound DNA", async () => {
  const { ArtistsPage } = await import("./Artists");
  remote.mockImplementation((_m: string, path: string) =>
    Promise.resolve(
      path === "/v1/artists" ? { artists: [artist] }
        : path.endsWith("/matching-packs") ? { packs: [{ id: "p2", title: "Neon Skies", match: 87, sounds: 40 }] }
        : artist,
    ));
  call.mockResolvedValue([{ id: "s1", name: "Glide Lead", pack: "P", color: "mint", bpm: 150, key: "F minor", waveform: [0.2, 0.8] }]);
  const searchFor = vi.fn();
  const openPack = vi.fn();
  const w = { packs: [{ id: "p1", name: "Bass Pack", count: 10, color: "mint", genre: "Bass" }], toggle: vi.fn(), openPack, searchFor } as never;
  render(<ArtistsPage w={w} />);
  expect(await screen.findByRole("heading", { name: "Melodic Bass" })).toBeTruthy(); // featured slider
  fireEvent.click(screen.getAllByRole("button", { name: /Melodic Bass/ })[0]);
  expect(await screen.findByText("Glide Lead")).toBeTruthy();
  expect(screen.getByText("150 BPM · F minor")).toBeTruthy();
  expect(screen.getByText("75%")).toBeTruthy(); // Synth 6 of 8
  expect(screen.getAllByText("Bass Pack").length).toBeGreaterThan(0);
  expect(document.querySelectorAll("img").length).toBe(0); // inspired pages never show artist photos
  expect(screen.getByRole("img", { name: /Instrument mix|สัดส่วนเครื่องดนตรี/ })).toBeTruthy(); // DNA radar
  expect(await screen.findByText(/#1/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: /Neon Skies/ }));
  expect(openPack).toHaveBeenCalledWith("p2");
  fireEvent.click(screen.getByRole("button", { name: "Future Bass" }));
  expect(searchFor).toHaveBeenCalledWith("Future Bass");
});

it("makes safe page addresses from names", async () => {
  const { slugify } = await import("../admin/ArtistAdmin");
  expect(slugify("Melodic Bass Vol. 2!")).toBe("melodic-bass-vol-2");
});
