import { ArrowUpCircle } from "lucide-react";
import { t } from "../../lib/i18n";
import { setAutoCheck, setChannel, useUpdates, setUpdateSound } from "../../lib/updates";
import { ReleaseNotes, UpdateAction, updateSummary } from "../../app/shell/UpdateCard";
import { GlassSwitch } from "../../components/glassyui/glass-switch";

/** Settings → Updates: version, channel, automatic checks and the update itself. */
export function UpdatesPanel() {
  const u = useUpdates();
  const checked = u.checkedAt ? new Date(u.checkedAt).toLocaleString() : "";
  return (
    <div className="settings-panel">
      <section className="update-panel">
        <header>
          <span className="update-panel-icon" aria-hidden>
            <ArrowUpCircle size={22} />
          </span>
          <div>
            <h2>{t("Updates")}</h2>
            <p aria-live="polite">{updateSummary(u)}</p>
          </div>
          <UpdateAction u={u} />
        </header>
        <dl className="update-facts">
          <div>
            <dt>{t("This version")}</dt>
            <dd>{u.current || "—"}</dd>
          </div>
          <div>
            <dt>{t("Newest release")}</dt>
            <dd>{u.available?.version ?? (u.latestKnown || "—")}</dd>
          </div>
          <div>
            <dt>{t("Last checked")}</dt>
            <dd>{checked || "—"}</dd>
          </div>
        </dl>
        {u.available?.notes && (
          <div className="update-notes">
            <h3>{t("What's new")}</h3>
            <ReleaseNotes text={u.available.notes} />
          </div>
        )}
      </section>
      <section className="update-options">
        <div className="update-option">
          <div>
            <strong>{t("Release channel")}</strong>
            <small>{t("Beta gets new features first and may have rough edges.")}</small>
          </div>
          <div className="update-channel" role="radiogroup" aria-label={t("Release channel")}>
            {(["stable", "beta"] as const).map((channel) => (
              <button
                key={channel}
                type="button"
                role="radio"
                aria-checked={u.channel === channel}
                className={u.channel === channel ? "active" : ""}
                disabled={u.status === "downloading"}
                onClick={() => setChannel(channel)}
              >
                <span>{t(channel === "stable" ? "Stable" : "Beta")}</span>
                {u.defaultChannel === channel && <small>{t("default")}</small>}
              </button>
            ))}
          </div>
        </div>
        <div className="update-option">
          <div>
            <strong>{t("Check automatically")}</strong>
            <small>{t("Look for a new version on launch and as soon as one is published. Installing always waits for you.")}</small>
          </div>
          <GlassSwitch checked={u.autoCheck} onCheckedChange={setAutoCheck} aria-label={t("Check automatically")} />
        </div>
        <div className="update-option">
          <div>
            <strong>{t("Update sound")}</strong>
            <small>{t("Play a sound when an update is found or ready to install")}</small>
          </div>
          <GlassSwitch checked={u.sound} onCheckedChange={setUpdateSound} aria-label={t("Update sound")} />
        </div>
      </section>
    </div>
  );
}
