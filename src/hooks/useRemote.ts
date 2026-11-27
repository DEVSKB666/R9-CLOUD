import { useCallback, useEffect, useRef, useState } from "react";
import { remote } from "../api";
import { readCached, subscribe } from "../remoteCache";

/**
 * Backend data for a page: shows the last known copy at once (no spinner when
 * revisiting a page) and refreshes it in the background. `path = null` skips.
 */
export function useRemote<T>(path: string | null) {
  const [data, setData] = useState<T | undefined>(() => (path ? readCached<T>(path)?.data : undefined));
  const [error, setError] = useState<unknown>(null);
  const [loading, setLoading] = useState(false);
  const current = useRef(path);
  current.current = path;

  const refresh = useCallback(async () => {
    if (!path) return;
    setLoading(true);
    try {
      const fresh = await remote<T>("GET", path);
      if (current.current === path) {
        setData(fresh);
        setError(null);
      }
    } catch (e) {
      if (current.current === path) setError(e);
    } finally {
      if (current.current === path) setLoading(false);
    }
  }, [path]);

  useEffect(() => {
    if (!path) {
      setData(undefined);
      return;
    }
    setData(readCached<T>(path)?.data);
    const off = subscribe(path, (d) => setData(d as T));
    void refresh();
    return () => {
      off();
    };
  }, [path, refresh]);

  /** True only while there is nothing to show yet. */
  return { data, error, loading: loading && data === undefined, refreshing: loading, refresh };
}
