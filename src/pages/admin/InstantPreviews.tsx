import { readCached } from "../../lib/remoteCache";
import { useCallback, useEffect, useState } from "react";
import { RefreshCw, Zap } from "lucide-react";
import { remote, errorMessage, isUiPreview, bytes } from "../../lib/api";
import { t } from "../../lib/i18n";

type DeriveStatus = {
  enabled: boolean;
  total: number;
  ready: number;
  storageBytes: number;
  queued: number;
  running: number;
  failed: number;
  failures: { sampleId: string; error: string }[];
  perMinute: number;
  etaMinutes: number | null;
  version: string;
};

function eta(minutes: number | null) {
  if (minutes === null) return "—";
  if (minutes < 60) return `${minutes} ${t("min")}`;
  const hours = Math.floor(minutes / 60);
  return hours < 48 ? `${hours} ${t("h")} ${minutes % 60} ${t("min")}` : `${Math.round(hours / 24)} ${t("days")}`;
}

/** Owner view of the lossless instant-preview pipeline (conversion progress + server version). */
export function InstantPreviews() {
  const [status, setStatus] = useState<DeriveStatus | null>(() => readCached<DeriveStatus>("/v1/admin/derive")?.data ?? null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const load = useCallback(async () => {
    try {
      setStatus(await remote<DeriveStatus>("GET", "/v1/admin/derive"));
      setError("");
    } catch (e) {
      setError(errorMessage(e));
    }
  }, []);
  useEffect(() => {
    void load();
    const timer = setInterval(() => void load(), 10_000);
    return () => clearInterval(timer);
  }, [load]);
  if (!status) return error ? <p className="inline-error">{error}</p> : null;
  const percent = status.total ? Math.min(100, (status.ready / status.total) * 100) : 0;
  return (
    <article className="panel instant-previews" aria-label={t("Instant previews")}>
      <div className="instant-previews-head">
        <Zap size={20} />
        <div>
          <h3>{t("Instant previews")}</h3>
          <p>{t("Lossless copies on the CDN. Each sound is converted once; new packs are converted automatically.")}</p>
        </div>
        <span className="status-badge" title={t("Server version")}>v{status.version}</span>
      </div>
      <div className="instant-previews-bar" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(percent)}>
        <i style={{ width: `${percent}%` }} />
      </div>
      <p className="instant-previews-numbers">
        <strong>{status.ready.toLocaleString()}</strong> / {status.total.toLocaleString()} {t("sounds ready")} ({percent.toFixed(1)}%)
        {" · "}{t("queued")} {status.queued.toLocaleString()}
        {" · "}{t("converting")} {status.running}
        {" · "}{status.perMinute.toFixed(1)}/{t("min")}
        {" · "}{t("remaining")} {eta(status.etaMinutes)}
        {" · "}{t("CDN storage")} {bytes(status.storageBytes)}
      </p>
      {!status.enabled && <p className="inline-error">{t("Preview storage is not configured on the server.")}</p>}
      {status.failed > 0 && (
        <details>
          <summary>{status.failed} {t("could not be converted")}</summary>
          <ul>{status.failures.map((f) => <li key={f.sampleId}><code>{f.sampleId.slice(0, 12)}</code> {f.error}</li>)}</ul>
          <button className="button secondary" disabled={busy || isUiPreview} onClick={async () => {
            setBusy(true);
            try { await remote("POST", "/v1/admin/derive/retry", {}); await load(); }
            catch (e) { setError(errorMessage(e)); }
            finally { setBusy(false); }
          }}>
            <RefreshCw size={16} />{t("Retry failed")}
          </button>
        </details>
      )}
    </article>
  );
}
