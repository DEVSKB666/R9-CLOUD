import { useEffect, useRef, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { LogicalSize } from "@tauri-apps/api/dpi";
export function useWindowLayout() {
  const [width, setWidth] = useState(window.innerWidth);
  const [companion, setCompanion] = useState(window.innerWidth < 760);
  const [changing, setChanging] = useState(false);
  const previous = useRef({ width: 1280, height: 800 });
  useEffect(() => {
    const resized = () => setWidth(window.innerWidth);
    window.addEventListener("resize", resized);
    return () => window.removeEventListener("resize", resized);
  }, []);
  const mode =
    width >= 1440
      ? "wide"
      : width >= 1024
        ? "standard"
        : width >= 760
          ? "compact"
          : "companion";
  async function toggleCompanion() {
    if (changing) return;
    setChanging(true);
    try {
      const next = !companion;
      if (isTauri()) {
        const win = getCurrentWindow();
        if (next) {
          const scale = await win.scaleFactor();
          const size = (await win.innerSize()).toLogical(scale);
          previous.current = { width: size.width, height: size.height };
          await win.setMinSize(new LogicalSize(420, 480));
          await win.setSize(new LogicalSize(460, 600));
        } else {
          await win.setSize(
            new LogicalSize(
              Math.max(
                760,
                Math.min(previous.current.width, window.screen.availWidth - 24),
              ),
              Math.max(
                560,
                Math.min(
                  previous.current.height,
                  window.screen.availHeight - 24,
                ),
              ),
            ),
          );
          await win.setMinSize(new LogicalSize(760, 560));
        }
      }
      setCompanion(next);
    } finally {
      setChanging(false);
    }
  }
  return {
    width,
    mode,
    companion: companion || mode === "companion",
    changing,
    toggleCompanion,
  };
}
