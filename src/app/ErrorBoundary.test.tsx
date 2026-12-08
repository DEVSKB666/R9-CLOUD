import { fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { afterEach, expect, it, vi } from "vitest";

const call = vi.fn().mockResolvedValue(undefined);
vi.mock("../lib/api", async (orig) => ({ ...(await orig<typeof import("../lib/api")>()), call: (...args: unknown[]) => call(...args) }));

afterEach(() => {
  call.mockClear();
  vi.restoreAllMocks();
});

let broken = true;
function Screen() {
  if (broken) throw new Error("bad data");
  return <p>Library</p>;
}

it("shows a way back instead of an empty window, and logs the error", async () => {
  vi.spyOn(console, "error").mockImplementation(() => {});
  const { ErrorBoundary } = await import("./ErrorBoundary");
  broken = true;
  render(
    <ErrorBoundary>
      <Screen />
    </ErrorBoundary>,
  );
  expect(screen.getByRole("alert")).toBeTruthy();
  expect(call).toHaveBeenCalledWith("log_client_error", expect.objectContaining({ kind: "render", message: "bad data" }));

  broken = false;
  fireEvent.click(screen.getAllByRole("button")[0]);
  expect(screen.getByText("Library")).toBeTruthy();
});

it("switches language with the flag buttons", async () => {
  const { LanguagePicker } = await import("../components/LanguagePicker");
  function Host() {
    const [language, setLanguage] = useState<"th" | "en">("th");
    return <LanguagePicker value={language} onChange={setLanguage} />;
  }
  render(<Host />);
  const [th, en] = screen.getAllByRole("radio");
  expect(th.getAttribute("aria-checked")).toBe("true");
  expect(th.querySelector("svg")).toBeTruthy();
  fireEvent.click(en);
  expect(en.getAttribute("aria-checked")).toBe("true");
  expect(th.getAttribute("aria-checked")).toBe("false");
});
