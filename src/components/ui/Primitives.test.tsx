import { useState } from "react";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it } from "vitest";
import { Sheet } from "./Primitives";
import { t } from "../../lib/i18n";
it("Escape closes the drawer and restores focus to the latest trigger on repeated opens", async () => {
  function Example() {
    const [open, setOpen] = useState(false);
    return (
      <>
        <button onClick={() => setOpen(true)}>First trigger</button>
        <button onClick={() => setOpen(true)}>Second trigger</button>
        <Sheet open={open} onOpenChange={setOpen} title="Sound details">
          <input aria-label="Notes" />
        </Sheet>
      </>
    );
  }
  const user = userEvent.setup();
  render(<Example />);
  await user.click(screen.getByRole("button", { name: "First trigger" }));
  expect(screen.getByRole("dialog")).toBeTruthy();
  await user.keyboard("{Escape}");
  await waitFor(() =>
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "First trigger" }),
    ),
  );
  await user.click(screen.getByRole("button", { name: "Second trigger" }));
  await user.click(screen.getByRole("button", { name: t("Close") }));
  await waitFor(() =>
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Second trigger" }),
    ),
  );
  expect(screen.queryByRole("dialog")).toBeNull();
});

it("returns focus to a persistent fallback when a menu trigger has unmounted", async () => {
  function Example() {
    const [open, setOpen] = useState(false);
    return (
      <>
        <button id="persistent">Details toolbar</button>
        {!open && <button onClick={() => setOpen(true)}>Menu item</button>}
        <Sheet
          open={open}
          onOpenChange={setOpen}
          returnFocusFallback={() => document.getElementById("persistent")}
          title="Sound details"
        >
          <input aria-label="Notes" />
        </Sheet>
      </>
    );
  }
  const user = userEvent.setup();
  render(<Example />);
  await user.click(screen.getByRole("button", { name: "Menu item" }));
  await user.keyboard("{Escape}");
  await waitFor(() =>
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Details toolbar" }),
    ),
  );
});
