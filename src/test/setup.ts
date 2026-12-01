import { afterEach, vi } from "vitest";
import { cleanup } from "@testing-library/react";
afterEach(() => cleanup());
Object.defineProperty(window, "matchMedia", {
  writable: true,
  value: vi.fn((media: string) => ({
    matches: false,
    media,
    onchange: null,
    addListener: vi.fn(),
    removeListener: vi.fn(),
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
    dispatchEvent: vi.fn(),
  })),
});
Object.defineProperty(globalThis, "ResizeObserver", {
  writable: true,
  value: class {
    observe() {}
    unobserve() {}
    disconnect() {}
  },
});
Object.defineProperty(window, "PointerEvent", {
  writable: true,
  value: MouseEvent,
});
Object.defineProperty(HTMLElement.prototype, "scrollIntoView", {
  writable: true,
  value: vi.fn(),
});
Object.defineProperty(HTMLElement.prototype, "hasPointerCapture", {
  writable: true,
  value: () => false,
});
Object.defineProperty(HTMLElement.prototype, "setPointerCapture", {
  writable: true,
  value: vi.fn(),
});
Object.defineProperty(HTMLElement.prototype, "releasePointerCapture", {
  writable: true,
  value: vi.fn(),
});

// jsdom has no IntersectionObserver (motion's whileInView): report everything visible.
if (!("IntersectionObserver" in globalThis)) {
  class VisibleObserver {
    constructor(private callback: IntersectionObserverCallback) {}
    observe(target: Element) {
      this.callback([{ isIntersecting: true, target, intersectionRatio: 1 } as IntersectionObserverEntry], this as unknown as IntersectionObserver);
    }
    unobserve() {}
    disconnect() {}
    takeRecords() { return []; }
  }
  (globalThis as unknown as { IntersectionObserver: unknown }).IntersectionObserver = VisibleObserver;
}

// Backend responses are cached per page; tests must not see another test's data.
import { afterEach as afterEachCache } from "vitest";
import { clearRemoteCache } from "../lib/remoteCache";
afterEachCache(() => clearRemoteCache());

// findBy*/waitFor default to 1 s, which fails spuriously when the machine is busy
// (e.g. a Rust build running). Allow 4 s; assertions are unchanged.
import { configure } from "@testing-library/react";
configure({ asyncUtilTimeout: 4000 });
