import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";
import App from "../../app/App";
import { SignIn } from "./SignIn";
import { call, remote } from "../../lib/api";
import { t } from "../../lib/i18n";
import { previewCall } from "../../preview/bridge";

vi.mock("../../lib/api", async (original) => ({
  ...await original<typeof import("../../lib/api")>(), call: vi.fn(), remote: vi.fn(),
}));
beforeEach(() => {
  window.history.replaceState({}, "", "/?preview=1&account=customer");
  vi.mocked(call).mockImplementation((command, args = {}) => previewCall(command, args) as Promise<never>);
});
it("starts Google sign-in in Rust without requesting a password or MFA code", async () => {
  vi.mocked(call).mockResolvedValue({ authenticated: true, role: "customer", isOwner: false });
  const success = vi.fn();
  render(<SignIn notify={vi.fn()} onClose={vi.fn()} onSuccess={success}/>);
  expect(screen.queryByLabelText(t("Password"))).toBeNull();
  await userEvent.click(screen.getByRole("button", { name: t("Continue with Google") }));
  await waitFor(() => expect(success).toHaveBeenCalledOnce());
  expect(call).toHaveBeenCalledWith("sign_in_google");
  expect(call).not.toHaveBeenCalledWith("mfa_enroll");
});
it("keeps sign-in available for retry when Supabase restricts the project", async () => {
  const restriction = "Cloud sign-in is paused because the Supabase data transfer quota was exceeded.";
  vi.mocked(call).mockRejectedValue(restriction);
  const success = vi.fn();
  render(<SignIn notify={vi.fn()} onClose={vi.fn()} onSuccess={success}/>);
  await userEvent.click(screen.getByRole("button", { name: t("Continue with Google") }));
  expect((await screen.findByRole("alert")).textContent).toBe(t(restriction));
  expect((screen.getByRole("button", { name: t("Continue with Google") }) as HTMLButtonElement).disabled).toBe(false);
  expect(success).not.toHaveBeenCalled();
});
it("hides Owner navigation and connection controls for customer accounts", async () => {
  render(<App/>);
  await screen.findByRole("button", { name: t("Account") });
  expect(screen.queryByRole("button", { name: t("Owner console") })).toBeNull();
  await userEvent.click(screen.getByRole("button", { name: t("Settings") }));
  await screen.findByRole("button", { name: t("Appearance") });
  expect(screen.queryByRole("button", { name: t("Connections") })).toBeNull();
  expect(remote).not.toHaveBeenCalledWith(expect.anything(), expect.stringMatching(/^\/v1\/admin\//), expect.anything());
});
