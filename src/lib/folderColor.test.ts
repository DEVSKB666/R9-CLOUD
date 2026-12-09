import { expect, it } from "vitest";
import { folderColor } from "./folderColor";

it("maps a folder to a colour by the sound it names", () => {
  expect(folderColor("Kicks")).toBe(folderColor("Drum Loops"));
  expect(folderColor("808s")).toBe(folderColor("Bass"));
  expect(folderColor("Drums")).not.toBe(folderColor("Bass"));
  expect(folderColor("Vocals")).not.toBe(folderColor("FX"));
});

it("is deterministic and case-insensitive", () => {
  expect(folderColor("MyFolder")).toBe(folderColor("myfolder"));
  expect(folderColor("Zephyr")).toBe(folderColor("Zephyr"));
});

it("always returns a valid hex colour, including for unknown names", () => {
  for (const name of ["Zephyr", "random-123", "", "ยาว", "Section A"]) {
    expect(folderColor(name)).toMatch(/^#[0-9a-f]{6}$/);
  }
});
