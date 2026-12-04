export type CatalogConnection = "online" | "offline" | "unavailable";

/** How long the live catalog link may be gone before the user is told. */
export const LOST_AFTER_MS = 30_000;

/**
 * What the user hears about the live catalog link. A link that drops and
 * comes back within `delay` is not news: "lost" is said only after `delay`
 * without it, and "restored" only after "lost" was said.
 */
export function connectionAlerts(
  on: {
    lost: (status: Exclude<CatalogConnection, "online">) => void;
    restored: () => void;
    status: (status: CatalogConnection) => void;
  },
  delay = LOST_AFTER_MS,
) {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let told = false;
  return {
    update(status: CatalogConnection) {
      if (status === "online") {
        clearTimeout(timer);
        timer = undefined;
        if (told) on.restored();
        told = false;
        on.status("online");
        return;
      }
      if (timer || told) return;
      timer = setTimeout(() => {
        timer = undefined;
        told = true;
        on.lost(status);
        on.status(status);
      }, delay);
    },
    dispose() {
      clearTimeout(timer);
    },
  };
}
