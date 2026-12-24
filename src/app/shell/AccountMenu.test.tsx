import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Workspace } from "../../hooks/useWorkspace";
import { call } from "../../lib/api";
import { t } from "../../lib/i18n";
import { AccountMenu } from "./AccountMenu";

vi.mock("../../lib/api", async (original) => ({
  ...(await original<typeof import("../../lib/api")>()),
  call: vi.fn().mockResolvedValue(undefined),
}));

const navigate = vi.fn();
const signIn = vi.fn();
const show = (session: object) => {
  const w = {
    session: { authenticated: true, name: "Studio", email: "studio@example.com", role: "customer", ...session },
    stats: { vaultBytes: 2048 },
    connection: "online",
    refreshSession: vi.fn().mockResolvedValue(undefined),
    notify: vi.fn(),
  };
  render(<AccountMenu w={w as unknown as Workspace} navigate={navigate} signIn={signIn} />);
  return w;
};
const open = async () => {
  const trigger = screen.getByRole("button", { name: t("Account") });
  trigger.focus();
  fireEvent.keyDown(trigger, { key: "Enter" });
  await screen.findByRole("menu");
};

describe("AccountMenu", () => {
  beforeEach(() => vi.clearAllMocks());

  it("offers guests to sign in", () => {
    show({ authenticated: false });
    fireEvent.click(screen.getByRole("button", { name: t("Sign in") }));
    expect(signIn).toHaveBeenCalled();
  });

  it("opens from the keyboard and shows who is signed in", async () => {
    show({});
    await open();
    expect(screen.getByText("studio@example.com")).toBeTruthy();
    expect(screen.getByText(t("Library connected"))).toBeTruthy();
    expect(screen.queryByRole("menuitem", { name: t("Admin Web") })).toBeNull();
    fireEvent.keyDown(screen.getByRole("menuitem", { name: t("Settings") }), { key: "Enter" });
    expect(navigate).toHaveBeenCalledWith("settings");
  });

  it("shows Admin Web to the owner", async () => {
    show({ role: "owner", isOwner: true });
    await open();
    expect(screen.getByRole("menuitem", { name: t("Admin Web") })).toBeTruthy();
  });

  it("signs out", async () => {
    const w = show({});
    await open();
    fireEvent.click(screen.getByRole("menuitem", { name: t("Sign out") }));
    await waitFor(() => expect(w.notify).toHaveBeenCalled());
    expect(call).toHaveBeenCalledWith("sign_out");
    expect(w.refreshSession).toHaveBeenCalled();
  });
});
