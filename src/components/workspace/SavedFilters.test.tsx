import { fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { SavedFilters, activeFilters } from "./SavedFilters";

afterEach(() => localStorage.clear());

it("saves the current filters under a name and re-applies them", () => {
  const apply = vi.fn();
  const query = { text: "", offset: 0, instrument: "Bass", bpmMin: 130, bpmMax: 150 };
  const { rerender } = render(<SavedFilters query={query} search="808" apply={apply} />);
  fireEvent.click(screen.getByRole("button", { name: /Save filters|บันทึกตัวกรอง/ }));
  fireEvent.change(screen.getByRole("textbox"), { target: { value: "My trap kit" } });
  fireEvent.submit(screen.getByRole("textbox").closest("form")!);
  rerender(<SavedFilters query={{ text: "", offset: 0 }} search="" apply={apply} />);
  fireEvent.click(screen.getByRole("button", { name: "My trap kit" }));
  expect(apply).toHaveBeenCalledWith({ name: "My trap kit", search: "808", filters: { instrument: "Bass", bpmMin: 130, bpmMax: 150 } });
});

it("only keeps real filter fields", () => {
  expect(activeFilters({ text: "x", offset: 20, limit: 100, kind: "Loop", downloaded: false })).toEqual({ kind: "Loop" });
});
