import { describe, expect, it } from "vitest";
import { chips, clearChip, looksLikeSentence, parseKey, toQuery, type AiFilters } from "./aiSearch";

const base: AiFilters = { genres: [], types: [], instruments: [], bpmMin: null, bpmMax: null, key: null, text: "" };

describe("AI search filters", () => {
  it("reads keys the way the catalog stores them", () => {
    expect(parseKey("A minor")).toEqual({ keyRoot: "A", keyMode: "minor" });
    expect(parseKey("F#m")).toEqual({ keyRoot: "F#", keyMode: "minor" });
    expect(parseKey("Bb major")).toEqual({ keyRoot: "A#", keyMode: "major" });
    expect(parseKey("C")).toEqual({ keyRoot: "C" });
    expect(parseKey("not a key")).toEqual({});
    expect(parseKey(null)).toEqual({});
  });

  it("turns a sentence's filters into a catalog query and removable chips", () => {
    const f: AiFilters = { ...base, genres: ["Afro House"], types: ["kick", "clap"], bpmMin: 120, bpmMax: 124, key: "A minor", text: "warm" };
    expect(toQuery(f)).toEqual({ genre: "Afro House", instrument: undefined, types: ["kick", "clap"], bpmMin: 120, bpmMax: 124, keyRoot: "A", keyMode: "minor" });
    expect(chips(f).map((c) => c.label)).toEqual(["Afro House", "kick, clap", "120–124 BPM", "A minor"]);
    expect(chips({ ...base, bpmMin: 140, bpmMax: 140 })[0]!.label).toBe("140 BPM");
    expect(clearChip("bpm")).toEqual({ bpmMin: undefined, bpmMax: undefined });
    expect(chips(base)).toEqual([]);
  });

  it("asks the AI only for sentences", () => {
    expect(looksLikeSentence("808")).toBe(false);
    expect(looksLikeSentence("dark trap 808")).toBe(true);
  });
});
