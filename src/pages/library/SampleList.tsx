import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type PointerEvent } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import type { Delivery } from "../../app/shell/SoundActions";
import type { Workspace } from "../../hooks/useWorkspace";
import { needsWaveform, prioritizeWaveforms } from "../../hooks/waveforms";
import { t } from "../../lib/i18n";
import type { Sample, SampleView } from "../../lib/types";
import { SoundItem, type ItemActions } from "./SoundItem";
import { cardColumns, estimateRow } from "./views";

/** The edge of a card is brightest beside the pointer (after React Bits' BorderGlow).
    One listener for the grid; only the card under the pointer is touched. */
function lightEdge(event: PointerEvent) {
  const card = (event.target as Element).closest<HTMLElement>(".sample-card");
  if (!card) return;
  const box = card.getBoundingClientRect();
  card.style.setProperty("--gx", `${event.clientX - box.left}px`);
  card.style.setProperty("--gy", `${event.clientY - box.top}px`);
}

/** The scrolling list of sounds. It is its own component so that scrolling draws
    only the list again, not the filters, covers and folder tree around it. */
export function SampleList({ w, delivery, onDetails, view, checked, onCheck }: {
  w: Workspace;
  delivery: Delivery;
  onDetails: (sample: Sample) => void;
  view: SampleView;
  checked: string[];
  onCheck: (id: string, on: boolean) => void;
}) {
  const scroll = useRef<HTMLDivElement | null>(null);
  const [scrollBox, setScrollBox] = useState<HTMLDivElement | null>(null);
  const attachScroll = useCallback((el: HTMLDivElement | null) => {
    scroll.current = el;
    setScrollBox(el);
  }, []);
  const gallery = view === "gallery";
  const [columns, setColumns] = useState(1);
  useLayoutEffect(() => {
    if (!gallery || !scrollBox) return;
    const measure = () => setColumns(cardColumns(scrollBox.clientWidth));
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(scrollBox);
    return () => observer.disconnect();
  }, [gallery, scrollBox]);
  // Every view windows whole lines; a gallery line holds several cards.
  const perLine = gallery ? columns : 1;
  const virtual = useVirtualizer({
    count: Math.ceil(w.samples.length / perLine),
    getScrollElement: () => scroll.current,
    estimateSize: () => estimateRow(view, w.preferences?.density),
    overscan: gallery ? 2 : 5,
    getItemKey: (line) => `${view}:${w.samples[line * perLine].id}`,
  });
  useEffect(() => {
    virtual.measure();
  }, [w.preferences?.density, w.preferences?.textScale, view, perLine, virtual]);
  useEffect(() => {
    virtual.scrollToOffset(0);
  }, [w.listKey, virtual]);
  const visible = virtual.getVirtualItems();
  const waveformDemand = visible
    .flatMap((line) => w.samples.slice(line.index * perLine, (line.index + 1) * perLine))
    .flatMap((sample) => (needsWaveform(sample) ? [sample.id] : []))
    .slice(0, 16)
    .join(",");
  useEffect(() => {
    if (!waveformDemand) return;
    const timer = setTimeout(() => prioritizeWaveforms(waveformDemand.split(",")), 300);
    return () => clearTimeout(timer);
  }, [waveformDemand]);
  // Infinite scroll: load the next window when the view nears the last rows (or
  // when the whole list fits and more remain), so the list fills without paging.
  const lastVisible = visible.length ? (visible[visible.length - 1].index + 1) * perLine - 1 : 0;
  const hasMore = w.samples.length < w.total;
  useEffect(() => {
    if (hasMore && !w.loading && !w.loadingMore && !w.moreFailed && lastVisible >= w.samples.length - 12) void w.loadMore();
  }, [hasMore, w.loading, w.loadingMore, w.moreFailed, lastVisible, w.samples.length, w.loadMore]);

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
  const move = (index: number, key: string) => {
    const by = { ArrowDown: perLine, ArrowUp: -perLine, ArrowRight: 1, ArrowLeft: -1 }[key] ?? 0;
    const target = index - w.query.offset + by;
    // Up from the first line stays put instead of jumping to the first card.
    if (target < 0) return;
    const next = Math.min(w.samples.length - 1, target);
    const sample = w.samples[next];
    if (!sample) return;
    pendingFocus.current = sample.id;
    w.setSelected(sample);
    virtual.scrollToIndex(Math.floor(next / perLine), { align: "auto" });
  };

  // The workspace is a new object on every render. Rows get one lasting set of
  // actions that reads the current one, so they are not drawn again with it.
  const live = useRef({ w, delivery, onDetails, onCheck, move });
  useLayoutEffect(() => {
    live.current = { w, delivery, onDetails, onCheck, move };
  });
  const actions = useMemo<ItemActions>(() => ({
    play: (...args) => live.current.w.play(...args),
    toggle: (...args) => live.current.w.toggle(...args),
    choose: (...args) => live.current.w.choose(...args),
    favorite: (...args) => live.current.w.favorite(...args),
    openPack: (...args) => live.current.w.openPack(...args),
    fail: (...args) => live.current.w.fail(...args),
    prepare: (...args) => live.current.delivery.prepare(...args),
    drag: (...args) => live.current.delivery.drag(...args),
    select: (sample) => live.current.w.setSelected(sample),
    filterTag: (tag) => live.current.w.setQuery((q) => ({ ...q, tag, offset: 0 })),
    details: (sample) => live.current.onDetails(sample),
    check: (id, on) => live.current.onCheck(id, on),
    move: (index, key) => live.current.move(index, key),
  }), []);
  const marked = useMemo(() => new Set(checked), [checked]);

  return (
    <div
      className="sample-table"
      role={gallery ? "list" : "table"}
      aria-label={t("Sample library")}
      aria-rowcount={gallery ? undefined : w.total + 1}
      aria-colcount={gallery ? undefined : 6}
      aria-busy={w.loading}
    >
      {!gallery && (
        <div className="sample-table-head" role="row">
          {["SOUND", "WAVEFORM", "TIME", "KEY / BPM", "STATE", ""].map((s, i) => (
            <span role="columnheader" key={i}>
              {t(s)}
            </span>
          ))}
        </div>
      )}
      <div ref={attachScroll} className="sample-scroll" onPointerMove={gallery ? lightEdge : undefined}>
        {w.loading && !w.samples.length ? (
          <div className="sample-skeletons" role="status" aria-label={t("Loading sounds")}>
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
            // A new view fades in; scrolling and new results do not.
            key={view}
            className="virtual-rows"
            role={gallery ? "presentation" : "rowgroup"}
            style={{ height: virtual.getTotalSize() }}
          >
            {visible.map((line) => {
              const first = line.index * perLine;
              return (
                <div
                  className="virtual-row"
                  key={line.key}
                  data-index={line.index}
                  ref={virtual.measureElement}
                  style={{
                    transform: `translateY(${line.start}px)`,
                    ...(gallery && { gridTemplateColumns: `repeat(${perLine}, minmax(0, 1fr))` }),
                  }}
                >
                  {w.samples.slice(first, first + perLine).map((sample, i) => (
                    <SoundItem
                      key={sample.id}
                      layout={gallery ? "card" : "row"}
                      checked={marked.has(sample.id)}
                      sample={sample}
                      index={w.query.offset + first + i}
                      total={w.total}
                      selected={w.selected?.id === sample.id}
                      busy={w.busy === sample.id || delivery.preparing === sample.id}
                      transfer={delivery.transfers[sample.id]}
                      actions={actions}
                    />
                  ))}
                </div>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
}
