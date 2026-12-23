/**
 * Stale-while-revalidate cache for backend GET requests.
 *
 * The API is ~300-600 ms away per request (Thailand -> US VPS through Cloudflare),
 * so every page that fetched on open felt slow. Pages now render the last known
 * data immediately (memory, then localStorage across launches) and refresh it in
 * the background; identical in-flight requests are shared; writes invalidate the
 * related cached paths. Cached data is per account and cleared on sign-out.
 */
type Entry = { at: number; data: unknown };

const PREFIX = "r9.cache.v1:";
const MAX_PERSIST_BYTES = 256 * 1024;
const memory = new Map<string, Entry>();
/** Answers kept in memory; older ones are read back from storage or the server. */
const MEMORY_ENTRIES = 80;
function remember(k: string, entry: Entry) {
  memory.delete(k);
  memory.set(k, entry);
  while (memory.size > MEMORY_ENTRIES) memory.delete(memory.keys().next().value!);
}
/** Requests in flight; shared only while young, so one hung request (the HTTP
 *  client allows minutes) never blocks later refreshes of the same path. */
const inflight = new Map<string, { at: number; promise: Promise<unknown> }>();
const SHARE_MS = 8000;
const listeners = new Map<string, Set<(data: unknown) => void>>();
const SCOPE = "r9.cache.scope";

function storage(): Storage | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
}

/**
 * The account the cache belongs to. The last one is remembered, so the app
 * shows that account's data at once on launch (and offline), before the
 * account check with the server finishes.
 */
let scope = (() => {
  try {
    return storage()?.getItem(SCOPE) || "anon";
  } catch {
    return "anon";
  }
})();

const key = (path: string) => `${scope}|${path}`;

/** Cached data belongs to one account: switching or signing out drops it. */
export function setCacheScope(next: string) {
  if (next === scope) return;
  scope = next;
  memory.clear();
  try {
    storage()?.setItem(SCOPE, next);
  } catch {
    /* storage unavailable */
  }
}

export function clearRemoteCache() {
  memory.clear();
  inflight.clear();
  const s = storage();
  if (!s) return;
  try {
    for (const k of Object.keys(s)) if (k.startsWith(PREFIX)) s.removeItem(k);
  } catch {
    /* storage unavailable */
  }
}

export function readCached<T>(path: string): { data: T; at: number } | null {
  const hit = memory.get(key(path));
  if (hit) return hit as { data: T; at: number };
  const s = storage();
  if (!s) return null;
  try {
    const raw = s.getItem(PREFIX + key(path));
    if (!raw) return null;
    const entry = JSON.parse(raw) as Entry;
    remember(key(path), entry);
    return entry as { data: T; at: number };
  } catch {
    return null;
  }
}

function write(path: string, data: unknown) {
  const entry = { at: Date.now(), data };
  remember(key(path), entry);
  const s = storage();
  if (s) {
    try {
      const raw = JSON.stringify(entry);
      if (raw.length <= MAX_PERSIST_BYTES) s.setItem(PREFIX + key(path), raw);
    } catch {
      /* quota or private mode: memory only */
    }
  }
  listeners.get(key(path))?.forEach((fn) => fn(data));
}

/** Fetch through `fetcher`, sharing a request already in flight for the same path. */
export function revalidate<T>(path: string, fetcher: () => Promise<T>): Promise<T> {
  const k = key(path);
  const running = inflight.get(k);
  if (running && Date.now() - running.at < SHARE_MS) return running.promise as Promise<T>;
  const entry = { at: Date.now(), promise: Promise.resolve() as Promise<unknown> };
  const p = fetcher()
    .then((data) => {
      write(path, data);
      return data;
    })
    .finally(() => {
      if (inflight.get(k) === entry) inflight.delete(k);
    });
  entry.promise = p;
  inflight.set(k, entry);
  return p;
}

export function subscribe(path: string, fn: (data: unknown) => void) {
  const k = key(path);
  if (!listeners.has(k)) listeners.set(k, new Set());
  listeners.get(k)!.add(fn);
  return () => listeners.get(k)?.delete(fn);
}

/**
 * After a write, drop cached GETs of the same resource:
 * `/v1/admin/artists/x` invalidates everything under `/v1/artists` and
 * `/v1/admin/artists`; `/v1/admin/packs/x/metadata` invalidates packs data.
 */
export function invalidateFor(path: string) {
  const parts = path.split("?")[0].split("/").filter(Boolean); // ["v1","admin","artists","x"]
  const resource = parts[1] === "admin" ? parts[2] : parts[1];
  if (!resource) return;
  const related = (p: string) => p.split("?")[0].split("/").includes(resource);
  for (const k of [...memory.keys()]) {
    const p = k.slice(k.indexOf("|") + 1);
    if (related(p)) memory.delete(k);
  }
  const s = storage();
  if (!s) return;
  try {
    for (const k of Object.keys(s)) {
      if (!k.startsWith(PREFIX)) continue;
      const p = k.slice(k.indexOf("|") + 1);
      if (related(p)) s.removeItem(k);
    }
  } catch {
    /* storage unavailable */
  }
}
