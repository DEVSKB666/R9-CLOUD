import type { CSSProperties } from "react";
import type { Workspace } from "../../hooks/useWorkspace";
import { call } from "../../lib/api";
import { applyPreferences, t } from "../../lib/i18n";
import type { SampleView, Settings } from "../../lib/types";
import { SAMPLE_VIEWS } from "./views";

/** Saves run one after another, so quick clicks cannot end on an older choice. */
let saving: Promise<unknown> = Promise.resolve();
let latest = 0;

function save(settings: Settings, before: Settings, fail: (e: unknown) => void) {
  const mine = ++latest;
  saving = saving
    .then(() => (mine === latest ? call("save_settings", { settings }) : undefined))
    .catch((e) => {
      // A newer choice is already on screen and saves itself.
      if (mine === latest) applyPreferences(before);
      fail(e);
    });
}

/** Switches the library layout at once and remembers it with the other preferences. */
export function ViewSwitcher({ w, view }: { w: Workspace; view: SampleView }) {
  const choose = (sampleView: SampleView) => {
    const before = w.preferences;
    if (!before || sampleView === view) return;
    const settings = { ...before, sampleView };
    applyPreferences(settings);
    save(settings, before, w.fail);
  };
  const views = SAMPLE_VIEWS.filter(({ id }) => id !== "folder" || w.page !== "favorites");
  const at = views.findIndex(({ id }) => id === view);
  return (
    <div className="type-segments view-switcher" role="group" aria-label={t("Library view")} style={{ "--at": at } as CSSProperties}>
      {views.map(({ id, label, Icon }) => (
        <button
          key={id}
          type="button"
          data-view={id}
          aria-pressed={view === id}
          aria-label={t(label)}
          title={t(label)}
          onClick={() => choose(id)}
        >
          <Icon size={16} aria-hidden="true" />
        </button>
      ))}
    </div>
  );
}
