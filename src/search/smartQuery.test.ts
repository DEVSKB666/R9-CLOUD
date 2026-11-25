import { expect, it } from "vitest";
import { parseSmartQuery } from "./smartQuery";

it("extracts tempo, key and type and keeps the descriptive words", () => {
  const r = parseSmartQuery("dark 808 140 bpm F minor loops");
  expect(r.text).toBe("dark 808");
  expect(r.filters).toEqual({ bpmMin: 137, bpmMax: 143, keyRoot: "F", keyMode: "minor", kind: "Loop" });
  expect(r.recognised).toEqual(["140 BPM", "F minor", "Loops"]);
});

it("understands ranges, short key names and flats", () => {
  expect(parseSmartQuery("vocal chops 120-128 bpm Am").filters).toMatchObject({ bpmMin: 120, bpmMax: 128, keyRoot: "A", keyMode: "minor" });
  expect(parseSmartQuery("pad Bb maj").filters).toMatchObject({ keyRoot: "A#", keyMode: "major" });
  expect(parseSmartQuery("C#m pluck one shot").filters).toMatchObject({ keyRoot: "C#", keyMode: "minor", kind: "One-shot" });
});

it("does not misread ordinary words or bare numbers", () => {
  expect(parseSmartQuery("808 kick").filters).toEqual({});
  expect(parseSmartQuery("a capella").filters).toEqual({});
  expect(parseSmartQuery("Drum Loop 01").filters).toEqual({ kind: "Loop" });
  expect(parseSmartQuery("C major chords 9000 bpm").filters).toEqual({ keyRoot: "C", keyMode: "major" });
});
