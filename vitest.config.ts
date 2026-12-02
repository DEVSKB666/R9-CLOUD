import { defineConfig } from "vitest/config";
export default defineConfig({
  // node_modules is a symlink to node_modules.nosync (kept out of iCloud): keep the
  // symlink path so dependencies are still recognised as node_modules.
  resolve: { preserveSymlinks: true },
  test: {
    environment: "jsdom",
    setupFiles: ["./src/test/setup.ts"],
    // Generous for busy machines (Rust builds alongside); assertions are unchanged.
    testTimeout: 15000,
    include: ["src/**/*.test.{ts,tsx}"],
    restoreMocks: true,
    clearMocks: true,
  },
});
