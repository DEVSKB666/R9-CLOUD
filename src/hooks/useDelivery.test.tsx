import { act, renderHook, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useDelivery, type DeliveryTransport } from "./useDelivery";
import type { Sample } from "../lib/types";
vi.mock("@tauri-apps/api/core", () => ({ isTauri: () => false }));
const sample = { id: "a".repeat(64), name: "Fixture" } as Sample;
const invoke = vi.fn<DeliveryTransport>();
beforeEach(() => invoke.mockReset());
describe("native delivery intent", () => {
  it("uses only the selected ID and cancels the same gesture when the mouse is released", async () => {
    let finish!: (value: unknown) => void;
    invoke.mockImplementation((command) =>
      command === "start_sample_drag"
        ? new Promise((resolve) => {
            finish = resolve;
          })
        : Promise.resolve(null),
    );
    const notify = vi.fn(),
      refresh = vi.fn().mockResolvedValue(undefined);
    const { result } = renderHook(() => useDelivery(notify, refresh, invoke));
    let pending!: Promise<void>;
    act(() => {
      pending = result.current.drag(sample);
    });
    const args = invoke.mock.calls[0][1]!;
    expect(Object.keys(args).sort()).toEqual(["gestureId", "id"]);
    expect(args.id).toBe(sample.id);
    expect(args.gestureId).toMatch(/^[0-9a-f-]{36}$/);
    act(() => window.dispatchEvent(new Event("pointerup")));
    expect(invoke).toHaveBeenCalledWith("cancel_sample_drag", {
      gestureId: args.gestureId,
    });
    await act(async () => {
      finish({ status: "prepared" });
      await pending;
    });
    expect(
      invoke.mock.calls.filter(([cmd]) => cmd === "start_sample_drag"),
    ).toHaveLength(1);
    expect(notify).toHaveBeenCalledWith(
      "Ready. Drag this sound into your DAW.",
    );
    expect(refresh).toHaveBeenCalledTimes(1);
  });
  it("does not let an older completion clear a newer drag gesture", async () => {
    const finishes: ((value: unknown) => void)[] = [];
    invoke.mockImplementation((command) =>
      command === "start_sample_drag"
        ? new Promise((resolve) => finishes.push(resolve))
        : Promise.resolve(null),
    );
    const { result } = renderHook(() =>
      useDelivery(vi.fn(), vi.fn().mockResolvedValue(undefined), invoke),
    );
    let first!: Promise<void>, second!: Promise<void>;
    act(() => {
      first = result.current.drag(sample);
      second = result.current.drag({ ...sample, id: "b".repeat(64) });
    });
    const firstId = invoke.mock.calls[0][1]!.gestureId,
      secondId = invoke.mock.calls[1][1]!.gestureId;
    expect(firstId).not.toBe(secondId);
    await act(async () => {
      finishes[0]({ status: "prepared" });
      await first;
    });
    act(() => window.dispatchEvent(new Event("pointerup")));
    expect(invoke).toHaveBeenCalledWith("cancel_sample_drag", {
      gestureId: secondId,
    });
    await act(async () => {
      finishes[1]({ status: "prepared" });
      await second;
    });
  });
  it("reports transfer failure and never launches another drag automatically", async () => {
    let calls = 0;
    const failingTransport: DeliveryTransport = async () => {
      calls++;
      throw new Error("Connection lost");
    };
    const notify = vi.fn(),
      refresh = vi.fn();
    const { result } = renderHook(() =>
      useDelivery(notify, refresh, failingTransport),
    );
    await result.current.drag(sample);
    expect(notify).toHaveBeenCalledWith("Connection lost", true);
    expect(refresh).not.toHaveBeenCalled();
    act(() => window.dispatchEvent(new Event("pointerup")));
    expect(calls).toBe(1);
  });
  it("provides preparation as a keyboard alternative without starting native drag", async () => {
    invoke.mockResolvedValue({ path: "/permanent/fixture.wav" });
    const refresh = vi.fn().mockResolvedValue(undefined);
    const { result } = renderHook(() => useDelivery(vi.fn(), refresh, invoke));
    await act(async () => {
      await result.current.prepare(sample);
    });
    expect(invoke).toHaveBeenCalledWith("prepare_sample", { id: sample.id });
    expect(invoke).not.toHaveBeenCalledWith(
      "start_sample_drag",
      expect.anything(),
    );
    await waitFor(() => expect(result.current.preparing).toBe(""));
  });
});
