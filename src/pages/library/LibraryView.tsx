import { PackPrepare } from "./PackPrepare";
import { useCallback, useEffect, useRef, useState } from "react";
import { ArrowDownUp, CheckCircle2, ChevronLeft, LoaderCircle, SlidersHorizontal, X } from "lucide-react";
import { currentLanguage, t } from "../../lib/i18n";
import { remote } from "../../lib/api";
import { readCached } from "../../lib/remoteCache";
import type { Workspace } from "../../hooks/useWorkspace";
import type { Sample } from "../../lib/types";
import { PackArt } from "../../components/ui/Waveform";
import { GlassButton } from "../../components/glassyui/glass-button";
import { GlassPopover } from "../../components/ui/Primitives";
import type { Delivery } from "../../app/shell/SoundActions";
import { CatalogFilters } from "./CatalogFilters";
import { PackMediaTabs } from "../media/MediaCatalog";
import { BlurText, CountUp } from "../../components/reactbits";
import { EmptyCrate, SearchWave, UnpluggedCable } from "../../components/art";
import { parseSmartQuery } from "../../lib/search/smartQuery";
import { HomeShelf } from "./HomeShelf";
import { AiBadge, AiSearchChips } from "../../app/shell/AiSearch";
import { FeaturedChip, FeaturedCollections } from "./FeaturedCollections";
import { usePackInfo } from "../../hooks/usePackInfo";
import { folderColor } from "../../lib/folderColor";
import { SampleList } from "./SampleList";
import { FolderTree } from "./FolderTree";
import { ViewSwitcher } from "./ViewSwitcher";
import "./views.css";

/** Shows which filters were understood from a natural-language search. */
function SmartSearchHint({ search }: { search: string }) {
  const { recognised } = parseSmartQuery(search);
  if (!recognised.length) return null;
  return (
    <p className="smart-hint" role="status">
      <span>{t("Understood")}</span>
      {recognised.map((label) => <em key={label}>{label}</em>)}
    </p>
  );
}
function Filters({ w }: { w: Workspace }) {
  // Last known list first (works offline), refreshed in the background.
  const [categories, setCategories] = useState<
    { id: string; parentId: string | null; name: string }[]
  >(() => readCached<{ categories: { id: string; parentId: string | null; name: string }[] }>("/v1/categories")?.data.categories ?? []);
  useEffect(() => {
    let active = true;
    void remote<{
      categories: { id: string; parentId: string | null; name: string }[];
    }>("GET", "/v1/categories")
      .then((value) => {
        if (active) setCategories(value.categories);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, []);
  const patch = (
    key:
      | "categoryId"
      | "instrument"
      | "genre"
      | "kind"
      | "key"
      | "bpmMin"
      | "bpmMax",
    value: string,
  ) =>
    w.setQuery((q) => ({
      ...q,
      [key]: value
        ? key.startsWith("bpm")
          ? Number(value)
          : value
        : undefined,
      offset: 0,
    }));
  return (
    <div className="filters-form">
      {categories.length > 0 && (
        <label className="form-field">
          {t("Categories")}
          <select
            value={w.query.categoryId ?? ""}
            onChange={(e) => patch("categoryId", e.target.value)}
          >
            <option value="">{t("All categories")}</option>
            {categories.map((c) => (
              <option key={c.id} value={c.id}>
                {c.parentId
                  ? `${categories.find((p) => p.id === c.parentId)?.name ?? ""} / `
                  : ""}
                {c.name}
              </option>
            ))}
          </select>
        </label>
      )}
      <label className="form-field">
        {t("Instruments")}
        <select
          value={w.query.instrument ?? ""}
          onChange={(e) => patch("instrument", e.target.value)}
        >
          <option value="">{t("All instruments")}</option>
          {[
            "Drums",
            "Bass",
            "Synth",
            "Keys",
            "Guitar",
            "Vocals",
            "Percussion",
            "FX",
            "Other",
          ].map((v) => (
            <option key={v} value={v}>
              {t(v)}
            </option>
          ))}
        </select>
      </label>
      <label className="form-field">
        {t("Genres")}
        <select
          value={w.query.genre ?? ""}
          onChange={(e) => patch("genre", e.target.value)}
        >
          <option value="">{t("All genres")}</option>
          {[
            "Techno",
            "House",
            "Hip Hop",
            "Ambient",
            "Pop",
            "Electronic",
            "Uncategorized",
          ].map((v) => (
            <option key={v} value={v}>
              {t(v)}
            </option>
          ))}
        </select>
      </label>
      <div className="form-grid">
        <label className="form-field">
          {t("Type")}
          <select
            value={w.query.kind ?? ""}
            onChange={(e) => patch("kind", e.target.value)}
          >
            <option value="">{t("Any")}</option>
            <option value="Loop">{t("Loop")}</option>
            <option value="One-shot">{t("One-shot")}</option>
          </select>
        </label>
        <label className="form-field">
          {t("Key")}
          <select
            value={w.query.key ?? ""}
            onChange={(e) => patch("key", e.target.value)}
          >
            <option value="">{t("Any")}</option>
            {[
              "C",
              "C#",
              "D",
              "D#",
              "E",
              "F",
              "F#",
              "G",
              "G#",
              "A",
              "A#",
              "B",
            ].flatMap((k) =>
              ["minor", "major"].map((m) => (
                <option key={`${k} ${m}`}>
                  {k} {m}
                </option>
              )),
            )}
          </select>
        </label>
      </div>
      <div className="form-grid">
        {(["bpmMin", "bpmMax"] as const).map((key, i) => (
          <label className="form-field" key={key}>
            {t(i ? "Max BPM" : "Min BPM")}
            <input
              type="number"
              min="20"
              max="400"
              placeholder={t("Any")}
              value={w.query[key] ?? ""}
              onChange={(e) => patch(key, e.target.value)}
            />
          </label>
        ))}
      </div>
      <button className="text-button" onClick={w.reset}>
        {t("Reset filters")}
      </button>
    </div>
  );
}
export function LibraryView({
  w,
  delivery,
  onDetails,
}: {
  w: Workspace;
  delivery: Delivery;
  onDetails: (sample: Sample) => void;
}) {
  // Favorites cross every pack, so the folder tree has nothing to show there.
  const chosenView = w.preferences?.sampleView ?? "list";
  const view = chosenView === "folder" && w.page === "favorites" ? "list" : chosenView;
  const [checked,setChecked]=useState<string[]>([]);
  useEffect(()=>setChecked([]),[w.listKey]);
  const [filterOpen, setFilterOpen] = useState(false);
  const [folder, setFolder] = useState("");
  const hasMore = w.samples.length < w.total;
  const filters = [
    w.query.categoryId,
    w.query.instrument,
    w.query.genre,
    w.query.kind,
    w.query.key,
    w.query.bpmMin,
    w.query.bpmMax,
    w.query.matchBpm,
    w.query.keyRoot,
    w.query.keyMode,
    w.query.tag,
    w.query.folderPath,
    w.query.downloaded,
    w.query.ids?.length,
  ].filter(Boolean);
  const pack = w.packs.find((p) => p.id === w.pack);
  const info = usePackInfo(pack?.id);
  const packFolders = [...new Set((pack?.folders ?? []).filter(path => !folder || path.startsWith(folder + "/")).map(path => path.slice(folder ? folder.length + 1 : 0).split("/")[0]).filter(Boolean))].sort();
  // A folder picked in the tree can belong to another pack: it is applied once that pack is open.
  const folderAfterOpen = useRef("");
  useEffect(() => {
    const next = folderAfterOpen.current;
    folderAfterOpen.current = "";
    setFolder(next);
    w.setQuery(q => ({...q,folderPath:next || undefined,offset:0}));
  }, [w.pack]);
  const navigateFolder = (path: string) => {setFolder(path); w.setQuery(q => ({...q, folderPath:path || undefined,offset:0}));};
  const openFolder = (packId: string | undefined, path: string) => {
    if (packId === w.pack) return navigateFolder(path);
    folderAfterOpen.current = path;
    if (!packId) return w.setPack(undefined);
    w.openPack(packId);
    // Going from pack to pack in the tree keeps to the project's tempo.
    const { matchBpm, matchRange, matchHalfDouble, matchKey, sort } = w.query;
    if (matchBpm != null) w.setQuery(q => ({...q, matchBpm, matchRange, matchHalfDouble, matchKey, sort}));
  };
  const filtered = Boolean(w.search || w.pack || filters.length);
  const home = w.page === "library" && !filtered && w.packs.length > 0 && view !== "folder";
  const title =
    pack?.name ?? t(w.page === "favorites" ? "Favorites" : "Your sounds");
  const onCheck = useCallback((id: string, on: boolean) =>
    setChecked((v) => (on ? [...v.filter((other) => other !== id), id] : v.filter((other) => other !== id))), []);
  const content = w.error ? (
      <div className="empty-state" role="alert">
        <UnpluggedCable size={128} />
        <h2>{t("Could not load your library")}</h2>
        <p>{w.error}</p>
        <GlassButton
          lens={false}
          className="button secondary"
          onClick={() => void w.refresh()}
        >
          {t("Try again")}
        </GlassButton>
      </div>
    ) : !w.samples.length && !w.loading ? (
      <div className="empty-state">
        {filtered ? <SearchWave size={128} /> : <EmptyCrate size={128} />}
        <h2>
          {t(
            w.page === "favorites"
              ? "A home for your favorites"
              : filtered
                ? "No sounds found"
                : "Your library starts here",
          )}
        </h2>
        <p>
          {t(
            w.page === "favorites"
              ? "Tap a heart to keep the sounds you love close."
              : filtered
                ? "Try another search or clear your filters."
                : "Connect your workspace to discover your sound collection.",
          )}
        </p>
        <GlassButton
          lens={false}
          className="button secondary"
          onClick={() =>
            filtered
              ? w.reset()
              : w.page === "favorites"
                ? w.navigate("library")
                : void w.sync()
          }
        >
          {t(
            filtered
              ? "Reset filters"
              : w.page === "favorites"
                ? "Explore sounds"
                : "Sync library",
          )}
        </GlassButton>
      </div>
    ) : (
      <SampleList w={w} delivery={delivery} onDetails={onDetails} view={view} checked={checked} onCheck={onCheck} />
    );
  return (
    <section className="library-view" data-view={view} aria-label={t("Sample library")}>
      <PackMediaTabs w={w} />
      {home ? <HomeShelf w={w} /> : <div className="page-heading library-heading">
        <div>
          <div className="eyebrow">
            {t(
              w.page === "favorites" ? "SAVED FOR LATER" : "YOUR SOUND LIBRARY",
            )}
          </div>
          <BlurText key={title} text={title} className="page-title" />
        </div>
        <span className="heading-count">
          <CountUp to={w.total} duration={0.9} /> <span>{t("sounds")}</span>
        </span>
      </div>}
      {pack && (
        <div className="pack-detail-hero">
          <PackArt
            name={pack.name}
            color={pack.color}
            coverAssetId={pack.coverAssetId}
          />
          <div>
            <button className="text-button" onClick={() => w.navigate("packs")}>
              <ChevronLeft size={14} />
              {t("All packs")}
            </button>
            <h2>{pack.name}</h2>
            <p>
              {[pack.genre && t(pack.genre), `${pack.count.toLocaleString()} ${t("sounds")}`].filter(Boolean).join(" · ")}
            </p>
            {info?.artist && (
              <p className="pack-artist">
                {t("Artist")} <strong>{info.artist.name}</strong>
                {info.ai.artist && <AiBadge />}
              </p>
            )}
            {info?.description ? (
              currentLanguage() === "th" && info.descriptionTh ? (
                <p className="pack-description" title={info.description}>
                  {info.descriptionTh}
                  <AiBadge title="Translated by AI" />
                </p>
              ) : (
                <p className="pack-description">
                  {info.description}
                  {info.ai.description && <AiBadge />}
                </p>
              )
            ) : (
              <span>{t("Explore every sound in this pack")}</span>
            )}
            {!!info?.tags.length && (
              <div className="pack-tags" aria-label={t("Tags")}>
                {info.tags.map((tag) => (
                  <button key={tag} type="button" onClick={() => w.searchFor(tag)}>{tag}</button>
                ))}
              </div>
            )}
            <PackPrepare packId={pack.id}/>
          </div>
        </div>
      )}
      {pack && view !== "folder" && (packFolders.length > 0 || folder) && (
        <div className="pack-folder-tabs" role="group" aria-label={t("Pack folders")}>
          <button
            className={!folder ? "active" : ""}
            aria-pressed={!folder}
            onClick={() => {
              navigateFolder("");
            }}
          >
            {t("All")}
          </button>
          {folder.split("/").filter(Boolean).map((part,index,parts) => <button key={index} onClick={() => navigateFolder(parts.slice(0,index+1).join("/"))}>{part} /</button>)}
          {packFolders.map((name) => (
            <button
              key={name}
              className={`folder-leaf ${folder === name ? "active" : ""}`}
              aria-pressed={folder === name}
              style={{ ["--folder-accent" as string]: folderColor(name) }}
              onClick={() => {
                navigateFolder(folder ? `${folder}/${name}` : name);
              }}
            >
              <span className="folder-dot" aria-hidden="true" />
              {name}
            </button>
          ))}
        </div>
      )}
      <CatalogFilters w={w} />
      {w.page === "library" && view !== "folder" && !filtered && !w.search && <FeaturedCollections w={w} />}
      {checked.length>0&&<div className="batch-prepare-toolbar"><PackPrepare ids={checked}/><button className="text-button" onClick={()=>setChecked([])}>ยกเลิกการเลือก</button></div>}
      <SmartSearchHint search={w.search} />
      <AiSearchChips w={w} />
      <FeaturedChip w={w} />
      <div className="library-toolbar">
        <div
          className="type-segments"
          role="group"
          aria-label={t("Sample type")}
        >
          {[
            ["", "All"],
            ["Loop", "Loops"],
            ["One-shot", "One-shots"],
          ].map(([value, label]) => (
            <button
              key={value}
              aria-pressed={(w.query.kind ?? "") === value}
              onClick={() =>
                w.setQuery((q) => ({
                  ...q,
                  kind: value || undefined,
                  offset: 0,
                }))
              }
            >
              {t(label)}
            </button>
          ))}
        </div>
        <div className="toolbar-actions">
          <ViewSwitcher w={w} view={view} />
          <GlassPopover
            label="Filters"
            open={filterOpen}
            onOpenChange={setFilterOpen}
            className="filter-popover"
            trigger={
              <button
                className={`filter-trigger ${filters.length ? "active" : ""}`}
              >
                <SlidersHorizontal size={15} />
                <span>{t("Filters")}</span>
                {filters.length > 0 && (
                  <span className="filter-count">{filters.length}</span>
                )}
              </button>
            }
          >
            <Filters w={w} />
          </GlassPopover>
          <label className="sort-control">
            <ArrowDownUp size={14} />
            <select
              aria-label={t("Sort sounds")}
              value={(w.query.sort === "match" && w.query.matchBpm == null ? undefined : w.query.sort) ?? "recent"}
              onChange={(e) =>
                w.setQuery((q) => ({ ...q, sort: e.target.value, offset: 0 }))
              }
            >
              {[
                ...(w.query.matchBpm != null ? [["match", "Closest tempo"]] : []),
                ["recent", "Recently added"],
                ["name", "Name"],
                ["bpm", "BPM"],
                ["duration", "Duration"],
              ].map(([value, label]) => (
                <option key={value} value={value}>
                  {t(label)}
                </option>
              ))}
            </select>
          </label>
        </div>
      </div>
      {filtered && (
        <div className="active-filters">
          {pack && (
            <button onClick={() => w.setPack(undefined)}>
              {pack.name}
              <X size={12} />
            </button>
          )}
          {w.search && (
            <button onClick={() => w.searchFor("")}>
              “{w.search}”<X size={12} />
            </button>
          )}
        </div>
      )}
      {view === "folder" ? (
        <div className="library-browser">
          <FolderTree packs={w.packs} pack={w.pack} folder={folder} onOpen={openFolder} />
          {content}
        </div>
      ) : content}
      <div className="library-footer">
        <span>
          {w.loading && <LoaderCircle size={12} className="spin" />}
          <CheckCircle2 size={13} />
          <span>{t("DAW files stay in your permanent library")}</span>
        </span>
        {hasMore ? (
          <div className="library-loadmore" aria-live="polite">
            {w.loading || w.loadingMore ? (
              <span className="loadmore-status">
                <LoaderCircle size={13} className="spin" />
                {t("Loading more sounds…")}
              </span>
            ) : (
              <button type="button" className="loadmore-button" onClick={() => void w.loadMore()}>
                {t(w.moreFailed ? "Could not load more. Try again" : "Load more")}
              </button>
            )}
            <span className="loadmore-count">
              {w.samples.length.toLocaleString()} / {w.total.toLocaleString()}
            </span>
          </div>
        ) : w.total > 100 ? (
          <span className="loadmore-count">
            {w.total.toLocaleString()} {t("sounds")}
          </span>
        ) : null}
      </div>
    </section>
  );
}
