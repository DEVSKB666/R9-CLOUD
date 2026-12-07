import { beforeEach, describe, expect, it } from "vitest";
import { compareVersions, configureUpdates, getUpdateState, resetUpdatesForTest, updateRequired } from "./updates";

describe("updates", () => {
  beforeEach(() => {
    localStorage.clear();
    resetUpdatesForTest();
  });

  it("orders versions the way releases are tagged", () => {
    expect(compareVersions("0.2.0", "0.1.9")).toBe(1);
    expect(compareVersions("v0.2.0", "0.2.0")).toBe(0);
    expect(compareVersions("0.2.0-beta.1", "0.2.0")).toBe(-1);
    expect(compareVersions("0.2.0-beta.10", "0.2.0-beta.9")).toBe(1);
    expect(compareVersions("0.10.0", "0.9.0")).toBe(1);
  });

  it("requires an update only below the Admin's minimum", () => {
    expect(updateRequired({ current: "0.1.0", minimumVersion: "0.2.0" })).toBe(true);
    expect(updateRequired({ current: "0.2.0", minimumVersion: "0.2.0" })).toBe(false);
    expect(updateRequired({ current: "0.1.0", minimumVersion: "" })).toBe(false);
    expect(updateRequired({ current: "", minimumVersion: "0.2.0" })).toBe(false);
  });

  it("follows the Admin's channel unless the user picked one", () => {
    configureUpdates({ channel: "beta", minimumVersion: "0.2.0", latest: { version: "0.3.0" } });
    expect(getUpdateState()).toMatchObject({ channel: "beta", defaultChannel: "beta", minimumVersion: "0.2.0", latestKnown: "0.3.0" });
    localStorage.setItem("r9.updates.channel", "stable");
    configureUpdates({ channel: "beta" });
    expect(getUpdateState().channel).toBe("stable");
  });
});
