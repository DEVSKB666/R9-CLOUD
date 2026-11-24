import { isTauri } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import { remote } from "../api";
import type { Sample, WaveformSummary } from "../types";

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

function loadDetail(id: string, key: string) {
  let request = pendingDetails.get(key);
  if (!request) {
    request = remote<WaveformDetail>("GET", `/v1/waveforms/${id}`)
      .finally(() => pendingDetails.delete(key));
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
        const data = await loadDetail(id, key);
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
