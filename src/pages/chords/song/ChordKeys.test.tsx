import { describe, expect, it } from "vitest";
import { render, screen } from "@testing-library/react";
import { ChordKeys, chordKeys } from "./ChordKeys";

describe("chord on the keys", () => {
  it("plays the chord from its root, a slash bass below", () => {
    expect(chordKeys({ root: 9, quality: "min", bass: null }).notes).toEqual([9, 12, 16]);
    expect(chordKeys({ root: 0, quality: "maj", bass: 7 })).toEqual({ notes: [12, 16, 19], bass: 7 });
    expect(chordKeys({ root: 11, quality: "9", bass: null }).notes.every((n) => n < 25)).toBe(true);
    expect(chordKeys({ root: null, quality: null, bass: null }).notes).toEqual([]);
  });

  it("names the chord and its notes", () => {
    render(<ChordKeys span={{ start: 0, end: 1, label: "", root: 9, quality: "min", bass: null }} songKey={null} flats={false} caption="" />);
    expect(screen.getByText("Am")).toBeTruthy();
    expect(screen.getByText("A · C · E")).toBeTruthy();
  });
});
