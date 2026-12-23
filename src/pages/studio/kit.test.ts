import { describe, expect, it } from "vitest";
import { attempts, briefFromAi, briefFromTrack, describeBrief, matchQuery, SLOTS } from "./kit";

const slot = (id: string) => SLOTS.find((s) => s.id === id)!;

describe("kit builder", () => {
  it("reads the brief the AI understood", () => {
    const brief = briefFromAi({ genres: ["Afro House"], types: [], instruments: [], bpmMin: 120, bpmMax: 124, key: "A minor", text: "" });
    expect(brief).toEqual({ genre: "Afro House", bpm: 122, keyRoot: "A", keyMode: "minor" });
    expect(describeBrief(brief)).toBe("Afro House, 122 BPM, A minor");
  });

  it("drums ignore the key, tonal sounds follow it, loops follow the tempo", () => {
    const brief = { genre: "Afro House", bpm: 122, keyRoot: "A", keyMode: "minor" };
    expect(attempts(slot("kick"), brief)[0]).toEqual({ types: ["kick"], genre: "Afro House" });
    expect(attempts(slot("chord"), brief)[0]).toEqual({ types: ["chord"], genre: "Afro House", bpmMin: 119, bpmMax: 125, keyRoot: "A", keyMode: "minor" });
  });

  it("falls back to looser searches without repeating one", () => {
    const list = attempts(slot("chord"), { genre: "Afro House", bpm: 122, keyRoot: "A", keyMode: "minor" });
    expect(list.at(-1)).toEqual({ types: ["chord"] });
    expect(new Set(list.map((q) => JSON.stringify(q))).size).toBe(list.length);
    expect(attempts(slot("kick"), {})).toEqual([{ types: ["kick"] }]);
  });

  it("matches a track by its tempo and key", () => {
    const brief = briefFromTrack({ bpm: 127.6, key: "F# minor" });
    expect(matchQuery(brief)).toEqual({ bpmMin: 125, bpmMax: 131, keyRoot: "F#", keyMode: "minor" });
    expect(matchQuery(briefFromTrack({ bpm: null, key: null }))).toEqual({});
  });
});
