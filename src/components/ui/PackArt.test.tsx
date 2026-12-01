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
