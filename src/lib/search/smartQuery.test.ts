import { expect, it } from "vitest";
import { parseSmartQuery } from "./smartQuery";

it("extracts tempo, key and type and keeps the descriptive words", () => {
  const r = parseSmartQuery("dark 808 140 bpm F minor loops");
  expect(r.text).toBe("dark");
  expect(r.filters).toEqual({ bpmMin: 137, bpmMax: 143, keyRoot: "F", keyMode: "minor", kind: "Loop", types: ["808"] });
  expect(r.recognised).toEqual(["140 BPM", "F minor", "Loops", "808"]);
});

it("understands ranges, short key names and flats", () => {
  expect(parseSmartQuery("vocal chops 120-128 bpm Am").filters).toMatchObject({ bpmMin: 120, bpmMax: 128, keyRoot: "A", keyMode: "minor" });
  expect(parseSmartQuery("pad Bb maj").filters).toMatchObject({ keyRoot: "A#", keyMode: "major" });
  expect(parseSmartQuery("C#m pluck one shot").filters).toMatchObject({ keyRoot: "C#", keyMode: "minor", kind: "One-shot" });
});

it("does not misread ordinary words or bare numbers", () => {
  expect(parseSmartQuery("808 kick").filters).toEqual({ types: ["kick", "808"] });
  expect(parseSmartQuery("a capella").filters).toEqual({});
  expect(parseSmartQuery("Drum Loop 01").filters).toEqual({ kind: "Loop" });
  expect(parseSmartQuery("C major chords 9000 bpm").filters).toEqual({ keyRoot: "C", keyMode: "major", types: ["chord"] });
});

it("turns sound types and genres into filters, longest phrase first", () => {
  const r = parseSmartQuery("future bass vocal chops 150 bpm");
  expect(r.filters).toMatchObject({ textGenre: "Future Bass", textGenrePhrase: "future bass", types: ["vocal chop"], bpmMin: 147 });
  expect(r.filters).not.toHaveProperty("genre");
  expect(r.text).toBe("");
  expect(parseSmartQuery("hats").filters.types).toEqual(["hi-hat"]);
  expect(parseSmartQuery("deep house bass drum").filters).toMatchObject({ textGenre: "Deep House", types: ["kick"] });
  expect(parseSmartQuery("warm texture").text).toBe("warm");
});
