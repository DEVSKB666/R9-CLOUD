import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { SettingsPage } from "./SettingsPage";
import { call } from "../../lib/api";
import { previewCall } from "../../preview/bridge";
import { t } from "../../lib/i18n";
import type { Stats } from "../../lib/types";
vi.mock("../../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/api")>();
  return { ...actual, call: vi.fn() };
});
it("saves appearance locally without waiting on the cloud account or rescanning the library", async () => {
  const settings = await previewCall("get_settings", {});
  vi.mocked(call).mockResolvedValue(null).mockResolvedValueOnce(settings);
  const refreshSession = vi.fn(),
    refresh = vi.fn(),
    notify = vi.fn();
  render(
    <SettingsPage
      notify={notify}
      stats={
        {
          vaultBytes: 0,
          cacheBytes: 0,
          freeBytes: 10000,
          vaultPath: "/fixture",
        } as Stats
      }
      session={{
        authenticated: true,
        isOwner: true,
        role: "owner",
        credits: 0,
      }}
      onSignIn={vi.fn()}
      refreshSession={refreshSession}
      refresh={refresh}
    />,
  );
  await userEvent.click(
    await screen.findByRole("button", { name: t("Daylight") }),
  );
  await waitFor(() => expect(notify).toHaveBeenCalledWith("Settings saved."));
  expect(call).toHaveBeenCalledWith("save_settings", {
    settings: expect.objectContaining({ theme: "light" }),
  });
  expect(refreshSession).not.toHaveBeenCalled();
  expect(refresh).not.toHaveBeenCalled();
  expect(document.documentElement.dataset.theme).toBe("light");
});

it("does not save a drafted server URL when changing appearance, and keeps the draft in the form", async () => {
  const settings = await previewCall("get_settings", {});
  vi.mocked(call).mockResolvedValue(null).mockResolvedValueOnce(settings);
  const refreshSession = vi.fn(),
    notify = vi.fn();
  render(
    <SettingsPage
      notify={notify}
      stats={
        {
          vaultBytes: 0,
          cacheBytes: 0,
          freeBytes: 10000,
          vaultPath: "/fixture",
        } as Stats
      }
      session={{
        authenticated: true,
        isOwner: true,
        role: "owner",
        credits: 0,
      }}
      onSignIn={vi.fn()}
      refreshSession={refreshSession}
      refresh={vi.fn()}
    />,
  );
  const user = userEvent.setup();
  await user.click(
    await screen.findByRole("button", { name: t("Connections") }),
  );
  const input = await screen.findByLabelText(t("API URL"));
  await user.clear(input);
  await user.type(input, "https://draft.example.invalid");
  await user.click(screen.getByRole("button", { name: t("Appearance") }));
  await user.click(screen.getByRole("button", { name: t("Daylight") }));
  await waitFor(() => expect(notify).toHaveBeenCalledWith("Settings saved."));
  expect(call).toHaveBeenCalledWith("save_settings", {
    settings: expect.objectContaining({
      theme: "light",
      apiUrl: "http://127.0.0.1:8787",
    }),
  });
  expect(refreshSession).not.toHaveBeenCalled();
  await user.click(screen.getByRole("button", { name: t("Connections") }));
  expect((screen.getByLabelText(t("API URL")) as HTMLInputElement).value).toBe(
    "https://draft.example.invalid",
  );
});
