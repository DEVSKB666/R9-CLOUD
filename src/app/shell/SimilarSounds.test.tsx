import { fireEvent, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";

const remote = vi.fn();
const call = vi.fn();
vi.mock("../../lib/api", async (orig) => ({ ...(await orig<typeof import("../../lib/api")>()), remote: (...a: unknown[]) => remote(...a), call: (...a: unknown[]) => call(...a) }));

const sample = (id: string, name: string) => ({ id, name, pack: "Pack", color: "mint", source: "cloud" }) as never;

it("lists similar sounds with match % and re-queries with filters", async () => {
  const { SimilarSounds } = await import("./SimilarSounds");
  remote.mockResolvedValue({ status: "ready", results: [{ id: "b", match: 92 }, { id: "c", match: 81 }] });
  call.mockResolvedValue([sample("b", "Warm Pad"), sample("c", "Soft Keys")]);
  const w = { toggle: vi.fn(), choose: vi.fn() } as never;
  render(<SimilarSounds sample={sample("a", "Pad A")} w={w} />);
  expect(await screen.findByText("Warm Pad")).toBeTruthy();
  expect(screen.getByText("92%")).toBeTruthy();
  expect(remote).toHaveBeenLastCalledWith("GET", "/v1/sounds/a/similar?limit=24");
  fireEvent.click(screen.getByRole("button", { name: /Compatible key|คีย์เข้ากัน/ }));
  await screen.findByText("Warm Pad");
  expect(remote).toHaveBeenLastCalledWith("GET", "/v1/sounds/a/similar?limit=24&compatibleKey=true");
});

it("explains when the sound is still being analysed", async () => {
  const { SimilarSounds } = await import("./SimilarSounds");
  remote.mockResolvedValue({ status: "pending", results: [] });
  render(<SimilarSounds sample={sample("x", "New")} w={{} as never} />);
  expect(await screen.findByText(/still being analysed|ยังวิเคราะห์ไม่เสร็จ/)).toBeTruthy();
});
