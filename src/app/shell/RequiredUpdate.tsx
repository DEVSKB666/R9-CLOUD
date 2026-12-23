import { useEffect } from "react";
import { t } from "../../lib/i18n";
import { checkForUpdates, updateRequired, useUpdates } from "../../lib/updates";
import { ReleaseNotes, UpdateAction, updateSummary } from "./UpdateCard";

/**
 * Covers the app when the Admin set a minimum version above this one. Only a
 * known minimum blocks: when the server cannot be reached the app stays usable.
 */
export function RequiredUpdate() {
  const u = useUpdates();
  const required = updateRequired(u);
  useEffect(() => {
    if (required && u.status === "idle") void checkForUpdates();
  }, [required, u.status]);
  if (!required) return null;
  return (
    <div className="update-required" role="alertdialog" aria-modal="true" aria-labelledby="update-required-title">
      <div className="update-required-card">
        <h1 id="update-required-title">{t("Update R9 CLOUD to continue")}</h1>
        <p>
          {t("This version")} {u.current} {t("is no longer supported. Version")} {u.minimumVersion} {t("or newer is needed.")}
        </p>
        <p aria-live="polite">{updateSummary(u)}</p>
        {u.available?.notes && <ReleaseNotes text={u.available.notes} />}
        <UpdateAction u={u} />
      </div>
    </div>
  );
}
