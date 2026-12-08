import { useEffect, useRef, useState } from "react";
import { LoaderCircle, X } from "lucide-react";
import { Sheet } from "../../components/ui/Primitives";
import Particles from "../../components/reactbits/Particles";
import { StarBorder } from "../../components/reactbits";
import { LogoMark } from "../../components/art";
import { Avatar } from "../../components/ui/Avatar";
import { useEffects } from "../../motion/EffectsProvider";
import { t } from "../../lib/i18n";
import { call, errorMessage } from "../../lib/api";
import { isTauri } from "@tauri-apps/api/core";
import type { KnownAccount } from "../../lib/types";

type Notify = (message: string, error?: boolean) => void;
export function SignIn({ notify, onClose, onSuccess }: {
  notify: Notify; onClose: () => void; onSuccess: () => void;
}) {
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [accounts, setAccounts] = useState<KnownAccount[]>([]);
  const pending = useRef(false), mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    if (isTauri()) {
      void call<KnownAccount[]>("known_accounts")
        .then((list) => { if (mounted.current) setAccounts(list); })
        .catch(() => {});
    }
    return () => {
      mounted.current = false;
      if (pending.current) void call("cancel_google_sign_in").catch(() => {});
    };
  }, []);
  async function submit() {
    if (pending.current) return;
    pending.current = true; setBusy(true); setError("");
    try {
      await call("sign_in_google");
      if (mounted.current) {
        notify("Signed in. Welcome to your workspace."); onSuccess();
      }
    } catch (e) {
      if (mounted.current) { setError(t(errorMessage(e))); }
    } finally {
      pending.current = false;
      if (mounted.current) setBusy(false);
    }
  }
  function forget(email: string) {
    setAccounts((list) => list.filter((a) => a.email !== email));
    void call("forget_account", { email }).catch(() => {});
  }
  return <Sheet open onOpenChange={(open) => { if (!open) onClose(); }}
    title="Your sounds. Your space." description="Sign in with Google to open your sound library."
    side="center" className="signin-sheet">
    <SignInParticles />
    <div className="signin-form">
      <div className="modal-symbol"><LogoMark size={30}/></div>
      {error && <div className="inline-error" role="alert">{error}</div>}
      {accounts.length > 0 && !busy && (
        <ul className="signin-accounts">
          {accounts.map((a) => (
            <li key={a.email}>
              <button type="button" className="signin-account" onClick={() => void submit()}>
                <Avatar name={a.name} email={a.email} picture={a.picture} size={38} className="avatar signin-avatar" />
                <span className="signin-account-text">
                  <strong>{a.name || a.email.split("@")[0]}</strong>
                  <small>{a.email}</small>
                </span>
              </button>
              <button type="button" className="signin-forget" aria-label={t("Remove this account")} onClick={() => forget(a.email)}>
                <X size={15} />
              </button>
            </li>
          ))}
        </ul>
      )}
      <StarBorder className="signin-star">
      <button className="signin-google" type="button" disabled={!!busy}
        aria-busy={busy} onClick={() => void submit()}>
        {busy ? <LoaderCircle size={20} className="spin"/> : <GoogleMark/>}
        {t(busy ? "Waiting for Google…" : accounts.length > 0 ? "Use another account" : "Continue with Google")}
      </button>
      </StarBorder>
      <p className="signin-browser-note" role={busy ? "status" : undefined}>
        {t(busy ? "Complete sign-in in your browser. You will return to R9-CLOUD automatically." : "Your account opens securely in your browser.")}
      </p>
      {busy && <button className="button secondary full" type="button"
        onClick={() => void call("cancel_google_sign_in").catch((e) => setError(t(errorMessage(e))))}>{t("Cancel sign-in")}</button>}
      <p className="signin-role-note">{t("Your workspace access is assigned to your account.")}</p>
    </div>
  </Sheet>;
}
function SignInParticles() {
  const { level, visible } = useEffects();
  if (level === "off") return null;
  return <Particles particleCount={level === "full" ? 180 : 60} speed={0.06} paused={!visible || level !== "full"} />;
}
function GoogleMark() {
  return <svg aria-hidden="true" width="20" height="20" viewBox="0 0 48 48">
    <path fill="#EA4335" d="M24 9.5c3.54 0 6.71 1.22 9.21 3.6l6.85-6.85C35.9 2.38 30.47 0 24 0 14.62 0 6.51 5.38 2.56 13.22l7.98 6.19C12.43 13.72 17.74 9.5 24 9.5Z"/>
    <path fill="#4285F4" d="M46.98 24.55c0-1.57-.15-3.09-.38-4.55H24v9.02h12.94c-.58 2.96-2.26 5.48-4.78 7.18l7.73 6C44.4 38.03 46.98 31.87 46.98 24.55Z"/>
    <path fill="#FBBC05" d="M10.53 28.59A14.41 14.41 0 0 1 9.75 24c0-1.59.27-3.13.76-4.59l-7.98-6.19A23.87 23.87 0 0 0 0 24c0 3.87.93 7.53 2.56 10.78l7.97-6.19Z"/>
    <path fill="#34A853" d="M24 48c6.48 0 11.93-2.13 15.91-5.8l-7.73-6c-2.15 1.45-4.92 2.3-8.18 2.3-6.26 0-11.57-4.22-13.47-9.91l-7.98 6.19C6.51 42.62 14.62 48 24 48Z"/>
  </svg>;
}
