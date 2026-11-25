import { readFileSync } from "node:fs";
import { spawn } from "node:child_process";
import { fileURLToPath } from "node:url";
import path from "node:path";
import { startDevSession } from "./dev-session.mjs";
const root = fileURLToPath(new URL("../", import.meta.url));
const config = JSON.parse(readFileSync(path.join(root, "src-tauri/tauri.conf.json"), "utf8"));
const devUrl = config.build.devUrl;
let reuse = false;
try {
  const response = await fetch(new URL("/", devUrl), { signal: AbortSignal.timeout(1500) });
  const html = await response.text();
  // This project's Vite dev server (title is R9-CLOUD; older builds said SampleVault).
  reuse = response.ok && html.includes("/src/main.tsx") && (html.includes("R9-CLOUD") || html.includes("SampleVault"));
  if (!reuse && response.ok) throw new Error("Port 1420 is serving another project. Close that server first.");
} catch (error) {
  if (error.message?.includes("another project")) throw error;
}
// The SSH tunnel forwards 8787 to the owner-pilot API. Pilot sessions are signed
// with the pilot key, so playback and covers must also go to the pilot media
// (18788). Without the flag the app signs in, then gets 401 from production media.
if (process.env.SAMPLEVAULT_OWNER_PILOT === undefined) {
  try {
    const auth = await fetch("http://127.0.0.1:8787/v1/auth/config", { signal: AbortSignal.timeout(4000) }).then(r => r.json());
    if (auth.provider === "vps-google") {
      process.env.SAMPLEVAULT_OWNER_PILOT = "1";
      console.log("Owner-pilot API detected on 8787: using SAMPLEVAULT_OWNER_PILOT=1 (pilot media on 18788).");
    }
  } catch {
    console.warn("Could not read /v1/auth/config on 8787. Start the SSH tunnel before npm run desktop.");
  }
}
try {
 const api=process.env.SAMPLEVAULT_OWNER_PILOT==="1" ? "http://127.0.0.1:18787" : "http://127.0.0.1:8787";
 const health=await fetch(api+"/health",{signal:AbortSignal.timeout(1500)}).then(r=>r.json());
 if(!health.capabilities?.includes("archive-inspector")) console.warn("Backend is out of date: restart npm run server to enable ZIP inspection.");
} catch { console.warn("Backend connection is not ready. Check the configured API connection or SSH tunnel."); }
const override = {
  build: { devUrl, ...(reuse ? { beforeDevCommand: null } : {}) },
  app: { windows: config.app.windows.map(window => window.label === "main" ? { ...window, url: devUrl } : window) },
};
const devSession = await startDevSession();
const env = {
  ...process.env,
  CARGO_INCREMENTAL: "0",
  CARGO_BUILD_JOBS: "2",
  SAMPLEVAULT_DEV_SESSION_URL: devSession.url,
  SAMPLEVAULT_DEV_SESSION_SECRET: devSession.secret,
};
delete env.TAURI_CONFIG;
console.log(reuse ? "Using the running SampleVault Vite server." : "Starting SampleVault development servers.");
const child = spawn(path.join(root, "node_modules/.bin/tauri"),
  ["dev", "--config", JSON.stringify(override), ...process.argv.slice(2)],
  { cwd: root, env, stdio: "inherit" });
child.on("error", error => { devSession.close(); console.error(error.message); process.exitCode = 1; });
child.on("exit", code => { devSession.close(); process.exitCode = code ?? 1; });
for (const signal of ["SIGINT", "SIGTERM"]) process.on(signal, () => child.kill(signal));
