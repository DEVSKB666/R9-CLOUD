import { describe, expect, it } from "vitest";
import { detectPlatform, installNativeFeel, isBrowserShortcut } from "./nativeFeel";

const key = (k: string, mods: Partial<Record<"ctrlKey" | "metaKey" | "shiftKey" | "altKey", boolean>> & { code?: string } = {}) => ({
  key: k,
  ctrlKey: false,
  metaKey: false,
  shiftKey: false,
  altKey: false,
  ...mods,
});

describe("native feel", () => {
  it("tells Windows from macOS", () => {
    expect(detectPlatform("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Edg/131")).toBe("windows");
    expect(detectPlatform("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15")).toBe("mac");
  });

  it("blocks reload, print, find and dev tools, not app shortcuts", () => {
    expect(isBrowserShortcut(key("F5"))).toBe(true);
    expect(isBrowserShortcut(key("r", { ctrlKey: true }))).toBe(true);
    expect(isBrowserShortcut(key("p", { metaKey: true }))).toBe(true);
    expect(isBrowserShortcut(key("I", { ctrlKey: true, shiftKey: true }))).toBe(true);
    expect(isBrowserShortcut(key("k", { ctrlKey: true }))).toBe(false);
    expect(isBrowserShortcut(key(" "))).toBe(false);
    expect(isBrowserShortcut(key("c", { ctrlKey: true }))).toBe(false);
  });

  it("blocks the Mac inspector and history shortcuts", () => {
    // Cmd+Option+I gives key "ˆ" on a Mac; the physical key still says KeyI.
    expect(isBrowserShortcut(key("ˆ", { metaKey: true, altKey: true, code: "KeyI" }))).toBe(true);
    expect(isBrowserShortcut(key("∆", { metaKey: true, altKey: true, code: "KeyJ" }))).toBe(true);
    expect(isBrowserShortcut(key("[", { metaKey: true }))).toBe(true);
    expect(isBrowserShortcut(key("ArrowLeft", { altKey: true }))).toBe(true);
    expect(isBrowserShortcut(key("ArrowLeft"))).toBe(false);
  });

  it("keeps select-all for text fields and stops it on the app", () => {
    const stop = installNativeFeel(document, true);
    const div = document.createElement("div");
    const input = document.createElement("input");
    document.body.append(div, input);
    const press = (el: Element, init: KeyboardEventInit) => {
      const e = new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init });
      el.dispatchEvent(e);
      return !e.defaultPrevented;
    };
    expect(press(div, { key: "a", code: "KeyA", metaKey: true })).toBe(false);
    expect(press(input, { key: "a", code: "KeyA", metaKey: true })).toBe(true);
    expect(press(input, { key: "ArrowLeft", altKey: true })).toBe(true);
    expect(press(input, { key: "r", code: "KeyR", metaKey: true })).toBe(false);
    expect(document.documentElement.dataset.production).toBe("true");
    stop();
    expect(document.documentElement.dataset.production).toBeUndefined();
    div.remove();
    input.remove();
  });

  it("stops images and links being dragged out", () => {
    const stop = installNativeFeel(document, true);
    const img = document.createElement("img");
    document.body.append(img);
    const e = new Event("dragstart", { bubbles: true, cancelable: true });
    img.dispatchEvent(e);
    expect(e.defaultPrevented).toBe(true);
    stop();
    img.remove();
  });

  it("hides the browser menu everywhere, text fields included", () => {
    const stop = installNativeFeel(document, true);
    const div = document.createElement("div");
    const input = document.createElement("input");
    document.body.append(div, input);
    const open = (el: Element) => {
      const e = new MouseEvent("contextmenu", { bubbles: true, cancelable: true });
      el.dispatchEvent(e);
      return !e.defaultPrevented;
    };
    expect(open(div)).toBe(false);
    expect(open(input)).toBe(false);
    stop();
    expect(open(div)).toBe(true);
    div.remove();
    input.remove();
  });
});
