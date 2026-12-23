import { afterEach, describe, expect, it } from "vitest";
import { staleKeys } from "./handlers";
import { pushServer, resetServer, type ServerPayload, serverState } from "./server-live";

const payload = (at: number, cpu: number, ids = ["aaaaaaaaaaaa"]): ServerPayload => ({
  agent: { connected: true, error: "" },
  snapshot: {
    at,
    containers: ids.map((id) => ({
      id, name: "samplevault-owner-api-1", short: "api", project: "samplevault-owner", service: "api", image: "r9:abc", state: "running", status: "Up", health: "healthy",
      oomKilled: false, exitCode: 0, startedAt: 0, restarts: 0, restartPolicy: "", networkMode: "", critical: true, cpu, cpuLimit: 1, mem: 10, memLimit: 100,
      netRx: 0, netTx: 0, rxRate: 1, txRate: 2, blkRead: 0, blkWrite: 0, pids: 1, size: 0, imageSize: 0,
    })),
    services: [],
    totals: {},
  },
  cdn: { listeners: 3, events5m: 9, mediaOut: 100, apiOut: 5, edgeOut: 120, edgeIn: 7 },
  host: null,
});

describe("server live store", () => {
  afterEach(() => resetServer());

  it("keeps one point per snapshot and follows containers that come and go", () => {
    pushServer(payload(1000, 10));
    pushServer(payload(1000, 10));
    pushServer(payload(6000, 30, ["aaaaaaaaaaaa", "bbbbbbbbbbbb"]));
    const s = serverState();
    expect(s.containers.aaaaaaaaaaaa?.map((p) => p.cpu)).toEqual([10, 30]);
    expect(s.containers.bbbbbbbbbbbb).toHaveLength(1);
    expect(s.cdn.map((p) => p.edgeOut)).toEqual([120, 120]);
    pushServer(payload(11000, 5, ["bbbbbbbbbbbb"]));
    expect(serverState().containers.aaaaaaaaaaaa).toBeUndefined();
  });

  it("is capped at fifteen minutes", () => {
    for (let i = 0; i < 400; i++) pushServer(payload(i * 5000, i));
    expect(serverState().containers.aaaaaaaaaaaa).toHaveLength(180);
    expect(serverState().cdn).toHaveLength(180);
  });

  it("server updates go to the live store, not to a refetch", () => {
    expect(staleKeys({ type: "server.updated", resourceType: "server" })).toEqual([]);
  });
});
