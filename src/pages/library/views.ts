import { FolderTree, LayoutGrid, List, Rows3, type LucideIcon } from "lucide-react";
import type { SampleView, Settings } from "../../lib/types";

/** The layouts of the sample library, in the order they are offered. */
export const SAMPLE_VIEWS: { id: SampleView; label: string; Icon: LucideIcon }[] = [
  { id: "list", label: "List view", Icon: List },
  { id: "compact", label: "Compact view", Icon: Rows3 },
  { id: "gallery", label: "Gallery view", Icon: LayoutGrid },
  { id: "folder", label: "Folder view", Icon: FolderTree },
];

/** Space between cards; the same value as `--card-gap` in views.css. */
const CARD_GAP = 12;

/** How many cards fit side by side in a list this wide. */
export function cardColumns(width: number): number {
  const card = width < 560 ? 150 : 196;
  return Math.max(1, Math.floor((width + CARD_GAP) / (card + CARD_GAP)));
}

/** First guess of a line's height; the real one is measured once it is on screen. */
export function estimateRow(view: SampleView, density?: Settings["density"]): number {
  if (view === "gallery") return 256;
  if (view === "compact") return 36;
  return density === "compact" ? 52 : 62;
}
