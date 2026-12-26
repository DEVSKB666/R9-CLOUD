import { act, render } from "@testing-library/react";
import { expect, it, vi } from "vitest";

const call = vi.fn();
vi.mock("../../lib/api", async (orig) => ({ ...(await orig<typeof import("../../lib/api")>()), call: (...args: unknown[]) => call(...args) }));

it("loads a pack cover again after sign-in when the first attempts failed", async () => {
  vi.useFakeTimers();
  const { PackArt, retryCovers } = await import("./Waveform");
  call.mockRejectedValue(new Error("Sign in from the account menu"));
  const { container } = render(<PackArt color="rose" name="Night" coverAssetId="cover-1" />);
  // initial attempt + 2 retries, all fail while signed out
  await act(async () => { await vi.advanceTimersByTimeAsync(10_000); });
  expect(call).toHaveBeenCalledTimes(3);
  expect(container.querySelector("img")).toBeNull();

  // user signs in → workspace asks covers to retry
  call.mockResolvedValue("data:image/webp;base64,AAAA");
  await act(async () => { retryCovers(); await vi.advanceTimersByTimeAsync(0); });
  expect(container.querySelector("img")?.getAttribute("src")).toBe("data:image/webp;base64,AAAA");
  vi.useRealTimers();
});

it("keeps trying a missing cover, less and less often, and shows it when it arrives", async () => {
  vi.useFakeTimers();
  const { PackArt, resetCoversForTests } = await import("./Waveform");
  resetCoversForTests();
  call.mockReset();
  call.mockRejectedValue(new Error("not made yet"));
  const { container } = render(<PackArt name="Late" coverAssetId="cover-late" />);
  await act(async () => { await vi.advanceTimersByTimeAsync(120_000); });
  const tries = call.mock.calls.length;
  expect(tries).toBeGreaterThan(5);
  expect(tries).toBeLessThan(12);
  call.mockResolvedValue("data:image/webp;base64,BBBB");
  await act(async () => { await vi.advanceTimersByTimeAsync(61_000); });
  expect(container.querySelector("img")?.getAttribute("src")).toBe("data:image/webp;base64,BBBB");
  vi.useRealTimers();
});

it("loads at most six covers at once", async () => {
  vi.useFakeTimers();
  const { PackArt, resetCoversForTests } = await import("./Waveform");
  resetCoversForTests();
  call.mockReset();
  let open = 0, most = 0;
  call.mockImplementation(() => {
    open++; most = Math.max(most, open);
    return new Promise((r) => setTimeout(() => { open--; r("data:image/webp;base64,CC"); }, 100));
  });
  render(<>{Array.from({ length: 20 }, (_, i) => <PackArt key={i} coverAssetId={`c${i}`} />)}</>);
  await act(async () => { await vi.advanceTimersByTimeAsync(2_000); });
  expect(call).toHaveBeenCalledTimes(20);
  expect(most).toBe(6);
  vi.useRealTimers();
});

it("a pack without artwork gets a poster of its own that never changes", async () => {
  const { packPoster } = await import("../art/PackPoster");
  const { PackArt } = await import("./Waveform");
  for (let i = 0; i < 200; i++) expect(Object.values(packPoster(`Pack ${i} แพ็ก`)).join("")).not.toMatch(/NaN|undefined|Infinity/);
  expect(packPoster("Midnight Circuit")).not.toEqual(packPoster("Velvet Hours"));
  const { container } = render(<PackArt name="Velvet Hours" />);
  expect(container.querySelector(".poster-sun")?.getAttribute("d")).toBe(packPoster("Velvet Hours").sun);
});
