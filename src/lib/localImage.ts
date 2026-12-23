import { isTauri } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import { call } from "./api";

/**
 * Photos from the web (artist pages) as the app shows them: kept on this
 * computer by the app (`remote_image`), so they appear at once and offline.
 * The window may only show local images, so a web address never goes into an
 * <img> directly. Outside the desktop app the address is used as it is.
 */
const known = new Map<string, Promise<string>>();
/** Photos kept in memory (each can be a megabyte); the rest reload from disk. */
const KEEP = 40;

export function localImage(url: string): Promise<string> {
  if (!isTauri() || !/^https:\/\//i.test(url)) return Promise.resolve(url);
  let image = known.get(url);
  if (!image) {
    image = call<string>("remote_image", { url }).catch((error: unknown) => {
      known.delete(url); // try again next time it is shown
      throw error;
    });
    known.set(url, image);
    if (known.size > KEEP) known.delete(known.keys().next().value!);
  }
  return image;
}

/** The photos that are ready, in the order given; missing ones are left out. */
export function useLocalImages(urls: string[]): string[] {
  const key = urls.join("\n");
  const [ready, setReady] = useState<Record<string, string>>({});
  useEffect(() => {
    let active = true;
    for (const url of key ? key.split("\n") : []) {
      localImage(url)
        .then((src) => active && setReady((r) => (r[url] === src ? r : { ...r, [url]: src })))
        .catch(() => {});
    }
    return () => {
      active = false;
    };
  }, [key]);
  return urls.flatMap((url) => (ready[url] ? [ready[url]] : []));
}

/** One photo, or undefined until it is ready. */
export function useLocalImage(url: string | undefined): string | undefined {
  return useLocalImages(url ? [url] : [])[0];
}
