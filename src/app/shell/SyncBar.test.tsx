import { render, screen } from "@testing-library/react";
import { expect, it } from "vitest";
import { SyncBar } from "./SyncBar";

it("tells how much of a new library has arrived, and nothing afterwards", () => {
  const { rerender, container } = render(<SyncBar progress={{ done: 16000, total: 32000 }} />);
  expect(screen.getByRole("progressbar").getAttribute("aria-valuenow")).toBe("50");
  expect(container.textContent).toContain("16,000 / 32,000");
  rerender(<SyncBar progress={{ done: 500, total: null }} />);
  expect(screen.getByRole("progressbar").hasAttribute("aria-valuenow")).toBe(false);
  rerender(<SyncBar progress={null} />);
  expect(container.innerHTML).toBe("");
});
