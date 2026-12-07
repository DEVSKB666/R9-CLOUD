import { useEffect, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { remote } from "../lib/api";
import { readCached } from "../lib/remoteCache";

/** What the server knows about a pack beyond the local catalog: its description, tags and artist. */
export interface PackInfo {
  id: string;
  description: string;
  /** The AI's Thai translation of the description, when it matches the text as it reads now. */
  descriptionTh: string;
  tags: string[];
  artist: { name: string; slug: string } | null;
  ai: { description: boolean; artist: boolean; descriptionTh?: boolean };
}

type PackList = { packs: Partial<PackInfo>[] };

function pick(list: PackList | null | undefined, id: string | undefined): PackInfo | null {
  const found = id ? list?.packs?.find((p) => p.id === id) : undefined;
  if (!found) return null;
  return {
    id: found.id!,
    description: typeof found.description === "string" ? found.description : "",
    descriptionTh: typeof found.descriptionTh === "string" ? found.descriptionTh : "",
    tags: Array.isArray(found.tags) ? found.tags.filter((t): t is string => typeof t === "string") : [],
    artist: found.artist && typeof found.artist === "object" && typeof found.artist.name === "string" ? found.artist : null,
    ai: { description: !!found.ai?.description, artist: !!found.ai?.artist, descriptionTh: !!found.ai?.descriptionTh },
  };
}

export function usePackInfo(id: string | undefined): PackInfo | null {
  const [list, setList] = useState<PackList | null>(() => readCached<PackList>("/v1/packs")?.data ?? null);
  useEffect(() => {
    if (!id || !isTauri()) return;
    let active = true;
    void remote<PackList>("GET", "/v1/packs")
      .then((value) => {
        if (active) setList(value);
      })
      .catch(() => {
        // Offline: the pack page shows what the local catalog has.
      });
    return () => {
      active = false;
    };
  }, [id]);
  return pick(list, id);
}
