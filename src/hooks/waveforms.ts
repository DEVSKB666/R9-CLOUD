import { isTauri } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import { call, remote } from "../lib/api";
import type { Sample, WaveformSummary } from "../lib/types";

export function needsWaveform(sample: Sample) {
  return sample.source === "cloud" && !sample.waveformV3;
}

export function hasWaveform(sample: Sample | null | undefined) {
  return Boolean(sample && (sample.waveformV3 || (sample.source !== "cloud" && sample.waveform.length)));
}

export function waveformCoverage(sample: Sample | null | undefined, duration: number) {
  if (!sample || duration <= 0) return 1;
  const seconds = sample.waveformV3 ? sample.waveformV3.frames / sample.waveformV3.rate : sample.waveformDuration ?? duration;
  return Math.max(0, Math.min(1, seconds / duration));
}

type WaveformDetail = {
  status: "pending" | "ready" | "unavailable";
  waveform?: WaveformSummary;
};

const pendingDetails = new Map<string, Promise<WaveformDetail>>();

/**
 * Waveforms the app kept on this computer (`waveform_load`/`waveform_save`).
 * A sound's waveform never changes once the server derived it, so it is
 * downloaded once and shown from disk after that, also offline.
 */
async function kept<T>(kind: "detail" | "v4", id: string): Promise<T | null> {
  try {
    const raw = await call<string | null>("waveform_load", { kind, id });
    return raw ? (JSON.parse(raw) as T) : null;
  } catch {
    return null;
  }
}

function keep(kind: "detail" | "v4", id: string, data: unknown) {
  void call("waveform_save", { kind, id, data: JSON.stringify(data) }).catch(() => {});
}

function loadDetail(id: string, key: string, version: string | undefined) {
  let request = pendingDetails.get(key);
  if (!request) {
    request = (async () => {
      const local = await kept<WaveformDetail>("detail", id);
      if (local?.status === "ready" && local.waveform && (!version || local.waveform.version === version)) return local;
      const data = await remote<WaveformDetail>("GET", `/v1/waveforms/${id}`);
      if (data.status === "ready" && data.waveform) keep("detail", id, data);
      return data;
    })().finally(() => pendingDetails.delete(key));
    pendingDetails.set(key, request);
  }
  return request;
}

export function useWaveformDetail(sample: Sample | null | undefined) {
  const [result, setResult] = useState<{key: string; data: WaveformDetail}>();
  const id = sample?.source === "cloud" ? sample.id : undefined;
  const version = sample?.waveformV3?.version;
  const key = `${id ?? ""}:${version ?? ""}`;
  useEffect(() => {
    if (!id || !isTauri() || !/^[a-f0-9]{64}$/.test(id)) return;
    let active = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const load = async () => {
      try {
        const data = await loadDetail(id, key, version);
        if (active && (!data.waveform || !version || data.waveform.version === version)) setResult({key, data});
        if (data.status !== "pending") return;
      } catch { if (version) return; }
      if (active) timer = setTimeout(() => void load(), 20_000);
    };
    void load();
    return () => { active = false; clearTimeout(timer); };
  }, [id, key, version]);
  return result?.key === key ? result.data : undefined;
}

const requested = new Map<string, number>();

export function prioritizeWaveforms(ids: string[], selected = false) {
  if (!isTauri()) return;
  const now = Date.now();
  const batch = ids.filter(id => /^[0-9a-f]{64}$/.test(id))
    .filter(id => now - (requested.get(`${selected}:${id}`) ?? 0) > 30_000)
    .slice(0, selected ? 1 : 16);
  if (!batch.length) return;
  for (const id of batch) requested.set(`${selected}:${id}`, now);
  while (requested.size > 256) requested.delete(requested.keys().next().value!);
  void remote("POST", "/v1/waveforms/prioritize", { ids: batch, selected }).catch(() => {
    for (const id of batch) requested.delete(`${selected}:${id}`);
  });
}

/** Waveform v4: min/max/RMS per channel plus low/mid/high band share per bin. */
export type WaveformLevelV4 = {
  bins: number;
  min: number[][];
  max: number[][];
  rms: number[][];
  bands: [number, number, number][];
};
export type WaveformV4 = {
  version: 4;
  frames: number;
  rate: number;
  channels: number;
  overview: WaveformLevelV4;
  detail: WaveformLevelV4;
};

/** One detailed waveform is most of a megabyte; the disk copy makes reloads cheap. */
const V4_IN_MEMORY = 24;
const v4Cache = new Map<string, Promise<WaveformV4 | null>>();

function loadV4(id: string) {
  let request = v4Cache.get(id);
  if (!request) {
    request = (async () => {
      const local = await kept<WaveformV4>("v4", id);
      if (local?.version === 4) return local;
      const data = await remote<WaveformV4 | { status: string }>("GET", `/v1/waveforms/${id}/v4`);
      if (!("version" in data) || data.version !== 4) return null;
      keep("v4", id, data);
      return data as WaveformV4;
    })().catch(() => null);
    v4Cache.set(id, request);
    // Pending results are retried on the next request; ready ones stay cached.
    void request.then((data) => { if (!data) v4Cache.delete(id); });
    if (v4Cache.size > V4_IN_MEMORY) v4Cache.delete(v4Cache.keys().next().value!);
  }
  return request;
}

/** Detailed v4 waveform for the player/inspector (null until the server has derived it). */
export function useWaveformV4(sample: Sample | null | undefined) {
  const id = sample?.source === "cloud" ? sample.id : undefined;
  const [result, setResult] = useState<{ id: string; data: WaveformV4 } | null>(null);
  useEffect(() => {
    if (!id || !isTauri() || !/^[a-f0-9]{64}$/.test(id)) return;
    let active = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const load = async () => {
      const data = await loadV4(id);
      if (!active) return;
      if (data) setResult({ id, data });
      else timer = setTimeout(() => void load(), 8000);
    };
    void load();
    return () => { active = false; clearTimeout(timer); };
  }, [id]);
  return result && result.id === id ? result.data : null;
}
