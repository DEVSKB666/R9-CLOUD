import { useEffect, useState } from "react";
import { ArrowUpCircle, ChevronDown, X } from "lucide-react";
import { t } from "../../lib/i18n";
import { startUpdateChecks, useUpdates } from "../../lib/updates";
import { ReleaseNotes, UpdateAction, updateSummary } from "./UpdateCard";
import "../../styles/updates.css";

/** Tells the user a new version is out, shows what changed and installs it in place. */
export function UpdateBanner() {
  const u = useUpdates();
  const [dismissed, setDismissed] = useState("");
  const [open, setOpen] = useState(false);
  useEffect(() => startUpdateChecks(), []);

  const visible = u.status === "available" || u.status === "downloading" || u.status === "ready" || (u.status === "error" && !!u.available);
  const key = `${u.status}:${u.available?.version ?? ""}`;
  if (!visible || dismissed === key) return null;
  return (
    <div className="update-banner" role="status">
      <div className="update-banner-row">
        <ArrowUpCircle size={16} aria-hidden />
        <span>{updateSummary(u)}</span>
        {u.available?.notes && (
          <button type="button" className="text-button" aria-expanded={open} onClick={() => setOpen((v) => !v)}>
            {t("What's new")} <ChevronDown size={13} className={open ? "flip" : ""} />
          </button>
        )}
        <UpdateAction u={u} />
        {u.status !== "downloading" && (
          <button type="button" className="icon-button" aria-label={t("Dismiss")} onClick={() => setDismissed(key)}>
            <X size={14} />
          </button>
        )}
      </div>
      {open && u.available?.notes && <ReleaseNotes text={u.available.notes} />}
    </div>
  );
}
