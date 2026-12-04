import { AnimatePresence, motion } from "motion/react";
import { AlertTriangle, ArrowUpRight, CheckCircle2, Info, X } from "lucide-react";
import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { dismissToast, getToasts, subscribeToasts, type Toast } from "../../lib/toast";
import { useEffects } from "../../motion/EffectsProvider";
import { t } from "../../lib/i18n";
import { PackArt } from "./Waveform";

const ICONS = { success: CheckCircle2, error: AlertTriangle, info: Info } as const;

/** The stack of notifications, top right. New ones slide in from the right;
 * each leaves on its own after its time (hovering pauses it) or when closed. */
export function Toaster() {
  const toasts = useSyncExternalStore(subscribeToasts, getToasts, getToasts);
  const { level } = useEffects();
  const still = level !== "full";
  return (
    <div className="toaster" aria-live="polite">
      <AnimatePresence initial={false}>
        {toasts.map((item) => (
          <motion.div
            key={item.id}
            layout={!still}
            initial={still ? { opacity: 0 } : { opacity: 0, x: 56, scale: 0.96 }}
            animate={still ? { opacity: 1 } : { opacity: 1, x: 0, scale: 1 }}
            exit={still ? { opacity: 0 } : { opacity: 0, x: 72, transition: { duration: 0.22, ease: [0.4, 0, 1, 1] } }}
            transition={still ? { duration: 0.15 } : { type: "spring", stiffness: 420, damping: 32 }}
          >
            <ToastCard item={item} />
          </motion.div>
        ))}
      </AnimatePresence>
    </div>
  );
}

function ToastCard({ item }: { item: Toast }) {
  const [paused, setPaused] = useState(false);
  const left = useRef(item.duration);
  const started = useRef(Date.now());
  useEffect(() => {
    if (!item.duration || paused) return;
    started.current = Date.now();
    const timer = setTimeout(() => dismissToast(item.id), left.current);
    return () => {
      clearTimeout(timer);
      left.current -= Date.now() - started.current;
    };
  }, [item.id, item.duration, paused]);
  const Icon = ICONS[item.kind];
  const hover = {
    onMouseEnter: () => setPaused(true),
    onMouseLeave: () => setPaused(false),
    onFocus: () => setPaused(true),
    onBlur: () => setPaused(false),
  };
  const timer = item.duration > 0 && (
    <i
      className="toast-timer"
      aria-hidden="true"
      style={{ animationDuration: `${item.duration}ms`, animationPlayState: paused ? "paused" : "running" }}
    />
  );
  if (item.pack) {
    const pack = item.pack;
    return (
      <div className={`toast-card pack-toast ${pack.newPack ? "is-new" : ""}`} role="status" {...hover}>
        <button
          className="pack-toast-open"
          onClick={() => {
            pack.open();
            dismissToast(item.id);
          }}
        >
          <span className="pack-toast-art">
            <PackArt small color={pack.color} name={pack.name} coverAssetId={pack.coverAssetId} />
          </span>
          <span className="pack-toast-text">
            <small>{pack.newPack ? t("New pack arrived") : t("New sounds")}</small>
            <strong>{pack.name}</strong>
            <span>
              {pack.count.toLocaleString()} {t("sounds")}
              <em>
                {t("Open")} <ArrowUpRight size={13} aria-hidden="true" />
              </em>
            </span>
          </span>
        </button>
        <button className="toast-close" aria-label={t("Dismiss")} onClick={() => dismissToast(item.id)}>
          <X size={14} />
        </button>
        {timer}
      </div>
    );
  }
  return (
    <div
      className={`toast-card ${item.kind}`}
      role={item.kind === "error" ? "alert" : "status"}
      onMouseEnter={() => setPaused(true)}
      onMouseLeave={() => setPaused(false)}
      onFocus={() => setPaused(true)}
      onBlur={() => setPaused(false)}
    >
      <span className="toast-icon" aria-hidden="true">
        <Icon size={17} />
      </span>
      <div className="toast-text">
        {item.title && <strong>{item.title}</strong>}
        <span>{item.message}</span>
      </div>
      <button className="toast-close" aria-label={t("Dismiss")} onClick={() => dismissToast(item.id)}>
        <X size={14} />
      </button>
      {item.duration > 0 && (
        <i
          className="toast-timer"
          aria-hidden="true"
          style={{ animationDuration: `${item.duration}ms`, animationPlayState: paused ? "paused" : "running" }}
        />
      )}
    </div>
  );
}
