import { PackPrepare } from "./PackPrepare";
import { memo, useEffect, useLayoutEffect, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { ArrowDownUp, ArrowUpRight, Check, CheckCircle2, ChevronLeft, ChevronRight, Cloud, GripVertical, Heart, LoaderCircle, Play, Pause, SlidersHorizontal, X } from "lucide-react";
import { currentLanguage, t } from "../../lib/i18n";
import { time, remote } from "../../lib/api";
import { readCached } from "../../lib/remoteCache";
import { useSamplePlayback, warmSample, cancelWarmSample } from "../../hooks/playback";
import type { Workspace } from "../../hooks/useWorkspace";
import type { Sample } from "../../lib/types";
import { hasWaveform, needsWaveform, prioritizeWaveforms, waveformCoverage } from "../../hooks/waveforms";
import { PackArt, Waveform } from "../../components/ui/Waveform";
import { GlassButton } from "../../components/glassyui/glass-button";
import { GlassPopover, IconButton } from "../../components/ui/Primitives";
import { SoundActions, type Delivery } from "../../app/shell/SoundActions";
import { CatalogFilters } from "./CatalogFilters";
import { PackMediaTabs } from "../media/MediaCatalog";
import { BlurText, CountUp } from "../../components/reactbits";
import { EmptyCrate, EqBars, SearchWave, UnpluggedCable } from "../../components/art";
import { parseSmartQuery } from "../../lib/search/smartQuery";
import { PackCard } from "../packs/PackCard";
import { AiBadge, AiSearchChips } from "../../app/shell/AiSearch";
import { FeaturedChip, FeaturedCollections } from "./FeaturedCollections";
import { usePackInfo } from "../../hooks/usePackInfo";
import { folderColor } from "../../lib/folderColor";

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
  const scroll = useRef<HTMLDivElement>(null);
  const [checked,setChecked]=useState<string[]>([]);
  useEffect(()=>setChecked([]),[w.pack,w.search,w.page]);
  const [filterOpen, setFilterOpen] = useState(false);
  const [folder, setFolder] = useState("");
  const virtual = useVirtualizer({
    count: w.samples.length,
    getScrollElement: () => scroll.current,
    estimateSize: () => (w.preferences?.density === "compact" ? 52 : 68),
    overscan: 5,
    getItemKey: (index) => w.samples[index].id,
  });
  useEffect(() => {
    virtual.measure();
  }, [w.preferences?.density, w.preferences?.textScale, virtual]);
  useEffect(() => {
    virtual.scrollToOffset(0);
  }, [w.query.offset, w.query.sort, w.pack, w.search, virtual]);
  const visible = virtual.getVirtualItems();
  const waveformDemand = visible.flatMap(row => {
    const sample = w.samples[row.index];
    return sample && needsWaveform(sample) ? [sample.id] : [];
  }).slice(0, 16).join(",");
  useEffect(() => {
    if (!waveformDemand) return;
    const timer = setTimeout(() => prioritizeWaveforms(waveformDemand.split(",")), 300);
    return () => clearTimeout(timer);
  }, [waveformDemand]);
  // Infinite scroll: load the next window when the view nears the last rows (or
  // when the whole list fits and more remain), so the list fills without paging.
  const lastVisible = visible.length ? visible[visible.length - 1].index : 0;
  const hasMore = w.samples.length < w.total;
  useEffect(() => {
    if (hasMore && !w.loading && lastVisible >= w.samples.length - 12) w.loadMore();
  }, [hasMore, w.loading, lastVisible, w.samples.length, w.loadMore]);
  const filters = [
    w.query.categoryId,
    w.query.instrument,
    w.query.genre,
    w.query.kind,
    w.query.key,
    w.query.bpmMin,
    w.query.bpmMax,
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
  useEffect(() => {setFolder(""); w.setQuery(q => ({...q,folderPath:undefined,offset:0}));}, [w.pack]);
  const navigateFolder = (path: string) => {setFolder(path); w.setQuery(q => ({...q, folderPath:path || undefined,offset:0}));};
  const filtered = Boolean(w.search || w.pack || filters.length);
  const title =
    pack?.name ?? t(w.page === "favorites" ? "Favorites" : "Your sounds");
  const pendingFocus = useRef<string | null>(null);
  useLayoutEffect(() => {
    if (!pendingFocus.current) return;
    const target = scroll.current?.querySelector<HTMLElement>(
      `[data-sample-id="${pendingFocus.current}"] .sample-select`,
    );
    if (target) {
      target.focus({ preventScroll: true });
      pendingFocus.current = null;
    }
  });
  const navigateRow = (index: number, direction: number) => {
    const next = Math.max(0, Math.min(w.samples.length - 1, index + direction));
    const sample = w.samples[next];
    if (!sample) return;
    pendingFocus.current = sample.id;
    w.setSelected(sample);
    virtual.scrollToIndex(next, { align: "auto" });
  };
  return (
    <section className="library-view" aria-label={t("Sample library")}>
      <PackMediaTabs w={w} />
      <div className="page-heading library-heading">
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
      </div>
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
      {pack && (packFolders.length > 0 || folder) && (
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
      {w.page === "library" && !filtered && !w.search && <FeaturedCollections w={w} />}
      {w.page === "library" && !filtered && w.packs.length > 0 && (
        <section className="pack-strip" aria-label={t("Your sample packs")}>
          <div className="section-caption">
            <h2>{t("Your packs")}</h2>
            <button className="text-button" onClick={() => w.navigate("packs")}>
              {t("View all")}
              <ChevronRight size={14} />
            </button>
          </div>
          <div className="pack-strip-grid">
            {w.packs.slice(0, 4).map((p) => (
              <PackCard
                pack={p}
                key={p.id}
                compact
                onOpen={() => w.openPack(p.id)}
              />
            ))}
          </div>
        </section>
      )}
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
              value={w.query.sort ?? "recent"}
              onChange={(e) =>
                w.setQuery((q) => ({ ...q, sort: e.target.value, offset: 0 }))
              }
            >
              {[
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
      {w.error ? (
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
        <div
          className="sample-table"
          role="table"
          aria-label={t("Sample library")}
          aria-rowcount={w.total + 1}
          aria-colcount={6}
          aria-busy={w.loading}
        >
          <div className="sample-table-head" role="row">
            {["SOUND", "WAVEFORM", "TIME", "KEY / BPM", "STATE", ""].map(
              (s, i) => (
                <span role="columnheader" key={i}>
                  {t(s)}
                </span>
              ),
            )}
          </div>
          <div ref={scroll} className="sample-scroll">
            {w.loading && !w.samples.length ? (
              <div
                className="sample-skeletons"
                role="status"
                aria-label={t("Loading sounds")}
              >
                {Array.from({ length: 8 }, (_, i) => (
                  <div className="sample-skeleton" key={i}>
                    <i />
                    <span />
                    <em />
                  </div>
                ))}
              </div>
            ) : (
              <div
                className="virtual-rows"
                role="rowgroup"
                style={{ height: virtual.getTotalSize() }}
              >
                {visible.map((row) => {
                  const sample = w.samples[row.index];
                  return (
                    <div
                      className="virtual-row"
                      key={row.key}
                      data-index={row.index}
                      data-sample-id={sample.id}
                      ref={virtual.measureElement}
                      style={{ transform: `translateY(${row.start}px)` }}
                    >
                      <SoundRow
                        checked={checked.includes(sample.id)}
                        onCheck={(on)=>setChecked(v=>on?[...v.filter(id=>id!==sample.id),sample.id]:v.filter(id=>id!==sample.id))}
                        sample={sample}
                        index={row.index}
                        selected={w.selected?.id === sample.id}
                        busy={
                          w.busy === sample.id ||
                          delivery.preparing === sample.id
                        }
                        transfer={delivery.transfers[sample.id]}
                        w={w}
                        delivery={delivery}
                        onDetails={onDetails}
                        onArrow={(direction) =>
                          navigateRow(row.index, direction)
                        }
                      />
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        </div>
      )}
      <div className="library-footer">
        <span>
          {w.loading && <LoaderCircle size={12} className="spin" />}
          <CheckCircle2 size={13} />
          <span>{t("DAW files stay in your permanent library")}</span>
        </span>
        {hasMore ? (
          <div className="library-loadmore" aria-live="polite">
            {w.loading ? (
              <span className="loadmore-status">
                <LoaderCircle size={13} className="spin" />
                {t("Loading more sounds…")}
              </span>
            ) : (
              <button type="button" className="loadmore-button" onClick={() => w.loadMore()}>
                {t("Load more")}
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
const SoundRow = memo(function SoundRow({
  checked, onCheck,
  sample: s,
  index,
  selected,
  busy,
  transfer,
  w,
  delivery,
  onDetails,
  onArrow,
}: {
  checked:boolean;
  onCheck:(on:boolean)=>void;
  sample: Sample;
  index: number;
  selected: boolean;
  busy: boolean;
  transfer: Delivery["transfers"][string] | undefined;
  w: Workspace;
  delivery: Delivery;
  onDetails: (s: Sample) => void;
  onArrow: (direction: number) => void;
}) {
  const audio = useSamplePlayback(s.id);
  const cancelWarm = cancelWarmSample;
  const warm = () => { if (s.source === "cloud") warmSample(s.id); };
  const receiving =
    transfer?.state === "downloading" ||
    transfer?.state === "verifying" ||
    transfer?.state === "preparing";
  const fraction =
    (transfer?.received ?? 0) / Math.max(1, transfer?.total ?? 0);
  return (
    <div
      className={`sample-row ${selected ? "selected" : ""} ${audio.playing ? "is-playing" : ""}`}
      role="row"
      aria-rowindex={w.query.offset + index + 2}
      aria-selected={selected}
      onPointerEnter={warm}
      onPointerLeave={cancelWarm}
      onFocus={warm}
      onBlur={cancelWarm}
      onDoubleClick={() => void w.play(s)}
    >
      <div className="sample-info" role="cell"><input type="checkbox" aria-label={`เลือก ${s.name}`} checked={checked} onChange={e=>onCheck(e.target.checked)} onDoubleClick={e=>e.stopPropagation()}/>
        <PackArt small name={s.pack} color={s.color} coverAssetId={s.coverAssetId}/>
        <button
          className="sample-play"
          onClick={() => void w.toggle(s)}
          aria-label={`${t(audio.playing ? "Pause" : "Preview")}: ${s.name}`}
        >
          {busy ? (
            <LoaderCircle size={16} className="spin" />
          ) : audio.playing ? (
            <>
              <EqBars size={16} className="eq-bars is-playing sample-play-eq" />
              <Pause size={16} fill="currentColor" className="sample-play-pause" />
            </>
          ) : (
            <Play size={16} fill="currentColor" />
          )}
        </button>
        <div className="sample-copy">
          <button
            className="sample-select"
            onClick={() => w.choose(s)}
            onKeyDown={(e) => {
              if (["ArrowUp", "ArrowDown"].includes(e.key)) {
                e.preventDefault();
                onArrow(e.key === "ArrowDown" ? 1 : -1);
              }
              if (e.code === "Space") {
                e.preventDefault();
                void w.toggle(s);
              }
            }}
          >
            <strong title={s.name}>{s.name}</strong>

            <span className="sample-mobile-meta">
              {s.bpm ? `${Math.round(s.bpm)} BPM` : "—"}
              <i />
              {s.key ?? "—"}
            </span>
          </button>
          <button
            className="sample-pack-link"
            title={s.pack}
            onClick={(e) => {
              e.stopPropagation();
              w.openPack(s.packId || s.pack);
            }}
            onDoubleClick={(e) => e.stopPropagation()}
          >
            {s.pack}
            <ArrowUpRight size={10} />
          </button>
          <div className="sample-tags">{s.tags.filter(tag=>!tag.includes("/")).slice(0,4).map(tag=><button key={tag} onClick={e=>{e.stopPropagation();w.setQuery(q=>({...q,tag,offset:0}));}}>{tag}</button>)}</div>
        </div>
      </div>
      <div className="sample-wave" role="cell">
        {hasWaveform(s) ? (
          <Waveform
            values={s.waveform}
            envelope={s.waveformV3?.peaks}
            lanes={s.waveformV3?.lanes}
            coverage={waveformCoverage(s, s.duration)}
            active={audio.playing}
            progress={audio.progress}
          />
        ) : (
          <span className="waveform-pending">
            {t(
              s.analysisState === "failed"
                ? "Preview unavailable · retry"
                : "Preparing waveform",
            )}
          </span>
        )}
      </div>
      <span className="sample-time" role="cell">
        {s.duration > 0 ? time(s.duration) : "—"}
      </span>
      <div className="sample-tonality" role="cell">
        <span>{s.key ?? "—"}</span>
        <small>{s.bpm ? `${Math.round(s.bpm)} BPM` : "—"}</small>
      </div>
      <span
        className={`sample-state ${s.ready ? "ready" : ""}`}
        role="cell"
        aria-label={t(
          receiving
            ? "Receiving original"
            : s.ready
              ? "Ready to drag"
              : "Original on cloud",
        )}
        title={t(s.ready ? "Ready to drag" : "Original on cloud")}
      >
        {receiving ? (
          <LoaderCircle className="spin" size={14} />
        ) : s.ready ? (
          <Check size={15} />
        ) : (
          <Cloud size={15} />
        )}
      </span>
      <div className="row-actions" role="cell">
        <IconButton
          label={`${t(s.favorite ? "Remove favorite" : "Favorite")}: ${s.name}`}
          className={`favorite ${s.favorite ? "is-favorite" : ""}`}
          aria-pressed={s.favorite}
          onClick={() => void w.favorite(s)}
        >
          <Heart size={15} fill={s.favorite ? "currentColor" : "none"} />
        </IconButton>
        <button
          className="drag-handle"
          aria-label={`${t("Drag into your DAW")}: ${s.name}`}
          title={t("Drag into your DAW")}
          aria-describedby="drag-help"
          onClick={(e) => {
            if (e.detail === 0) void delivery.prepare(s);
          }}
          onPointerDown={(e) => {
            if (e.button === 0) {
              e.preventDefault();
              w.setSelected(s);
              void delivery.drag(s);
            }
          }}
        >
          <GripVertical size={18} />
        </button>
        <SoundActions
          sample={s}
          workspace={w}
          delivery={delivery}
          onDetails={onDetails}
        />
      </div>
      {receiving && (
        <span
          className="row-transfer"
          role="progressbar"
          aria-label={t("Receiving original")}
          aria-valuenow={Math.round(fraction * 100)}
          aria-valuemin={0}
          aria-valuemax={100}
          style={{
            transform: `scaleX(${Math.min(1, Math.max(0.03, fraction))})`,
          }}
        />
      )}
    </div>
  );
},(a,b)=>a.sample===b.sample&&a.index===b.index&&a.checked===b.checked&&a.selected===b.selected&&a.busy===b.busy&&a.transfer===b.transfer&&a.w===b.w&&a.delivery===b.delivery&&a.onDetails===b.onDetails);
