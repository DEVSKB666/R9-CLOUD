import { t } from "../../lib/i18n";
import type { Workspace } from "../../hooks/useWorkspace";
import { BlurText, CountUp } from "../../components/reactbits";
import { EmptyCrate } from "../../components/art";
import { PackCard } from "./PackCard";

/** The Sample packs page: every pack in the library as a grid. */
export function PackGallery({ w }: { w: Workspace }) {
  return (
    <section className="page-layout">
      <div className="page-heading">
        <div>
          <div className="eyebrow">{t("A WORLD OF SOUND")}</div>
          <BlurText text={t("Sample packs")} className="page-title" />
          <p>{t("New folders become packs automatically.")}</p>
        </div>
        <span className="heading-count"><CountUp to={w.packs.length} /></span>
      </div>
      {w.packs.length ? (
        <div className="all-packs-grid">
          {w.packs.map((pack) => (
            <PackCard
              key={pack.id}
              pack={pack}
              onOpen={() => w.openPack(pack.id)}
            />
          ))}
        </div>
      ) : (
        <div className="empty-state">
          <EmptyCrate size={128} />
          <h2>{t("Your library starts here")}</h2>
          <p>
            {t("Connect your workspace to discover your sound collection.")}
          </p>
        </div>
      )}
    </section>
  );
}
