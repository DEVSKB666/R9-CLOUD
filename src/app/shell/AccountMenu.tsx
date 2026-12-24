import * as Menu from "@radix-ui/react-dropdown-menu";
import { CircleAlert, Cloud, CloudOff, ExternalLink } from "lucide-react";
import type { Workspace } from "../../hooks/useWorkspace";
import { bytes, call, errorMessage, openAdminWeb } from "../../lib/api";
import { t } from "../../lib/i18n";
import type { Page } from "../../lib/types";
import { AnimatedIcon } from "../../components/icons/AnimatedIcon";
import { Avatar } from "../../components/ui/Avatar";

const CONNECTION: Record<string, string> = {
  online: "Library connected",
  unavailable: "Cloud library unavailable",
  offline: "Available offline",
};

/** Who is signed in, at the top right of every page and window size. */
export function AccountMenu({ w, navigate, signIn }: {
  w: Workspace;
  navigate: (page: Page) => void;
  signIn: () => void;
}) {
  const { session } = w;
  if (!session.authenticated)
    return <button className="account-sign-in" onClick={signIn}>{t("Sign in")}</button>;

  const signOut = async () => {
    try {
      await call("sign_out");
      await w.refreshSession();
      w.notify("Signed out. Your local library is still available.");
    } catch (e) {
      w.notify(errorMessage(e), true);
    }
  };
  const Connection = w.connection === "unavailable" ? CircleAlert : w.connection === "offline" ? CloudOff : Cloud;

  return (
    <Menu.Root>
      <Menu.Trigger className="account-trigger" aria-label={t("Account")} title={session.email}>
        <Avatar name={session.name} email={session.email} picture={session.picture} />
      </Menu.Trigger>
      <Menu.Portal>
        <Menu.Content className="glass-menu account-menu" align="end" sideOffset={10} collisionPadding={12}>
          <div className="account-who">
            <Avatar name={session.name} email={session.email} picture={session.picture} size={44} />
            <div>
              <strong>{session.name || session.email?.split("@")[0]}</strong>
              <small title={session.email}>{session.email}</small>
              <small>
                {session.isOwner ? (
                  t("Owner account")
                ) : (
                  t(session.accessStatus === "pending" ? "Awaiting approval" : "Customer account")
                )}
              </small>
            </div>
          </div>
          <div className="account-library">
            <span className={`connection-icon ${w.connection}`}><Connection size={17} /></span>
            <span>{t(CONNECTION[w.connection] ?? "Local library")}</span>
            <small>{bytes(w.stats.vaultBytes)} {t("on this device")}</small>
          </div>
          <Menu.Item className="menu-item" onSelect={() => navigate("settings")}>
            <AnimatedIcon name="settings" size={17} />
            {t("Settings")}
          </Menu.Item>
          {session.role === "owner" && (
            <Menu.Item
              className="menu-item"
              onSelect={() => void openAdminWeb().catch((e) => w.notify(errorMessage(e), true))}
            >
              <AnimatedIcon name="shield" size={17} />
              {t("Admin Web")}
              <ExternalLink className="menu-item-end" size={14} aria-hidden />
            </Menu.Item>
          )}
          <Menu.Separator className="menu-separator" />
          <Menu.Item className="menu-item" onSelect={() => void signOut()}>
            <AnimatedIcon name="signOut" size={17} />
            {t("Sign out")}
          </Menu.Item>
        </Menu.Content>
      </Menu.Portal>
    </Menu.Root>
  );
}
