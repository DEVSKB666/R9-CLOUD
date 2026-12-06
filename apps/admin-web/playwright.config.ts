import { defineConfig, devices } from "@playwright/test";
import { CORE_URL, SESSION_SECRET, WEB_PORT, WEB_URL } from "./e2e/env";

/**
 * End-to-end against a real Core API (SQLite, test signing key) and the production
 * build of the Admin Web. Run `npm run build` first; the Core binary comes from
 * `cargo build -p samplevault-server` (override with CORE_BINARY).
 */
export default defineConfig({
  testDir: "./e2e",
  fullyParallel: false,
  workers: 1,
  retries: 0,
  reporter: [["list"]],
  timeout: 60_000,
  use: { baseURL: WEB_URL, trace: "retain-on-failure", locale: "th-TH" },
  projects: [{ name: "chromium", use: { ...devices["Desktop Chrome"] } }],
  webServer: [
    { command: "node e2e/start-core.mjs", url: `${CORE_URL}/health`, timeout: 120_000, reuseExistingServer: false, stdout: "ignore", stderr: "pipe" },
    {
      command: `npx next start -p ${WEB_PORT}`,
      url: `${WEB_URL}/api/health`,
      timeout: 120_000,
      reuseExistingServer: false,
      env: { CORE_API_INTERNAL_URL: CORE_URL, ADMIN_PUBLIC_URL: WEB_URL, ADMIN_SESSION_SECRET: SESSION_SECRET },
    },
  ],
});
