// Starts a throwaway Core API for the end-to-end run: SQLite in a temp dir, VPS sign-in
// mode with a test signing key, seeded staff and customers. Used as a Playwright webServer.
import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dirname, "../../..");
const binary = process.env.CORE_BINARY ?? join(root, "target/debug/r9-cloud-server");
const dir = mkdtempSync(join(tmpdir(), "r9-admin-e2e-"));
const db = join(dir, "e2e.sqlite");

const OWNER = "00000000-0000-4000-8000-0000000000e1";
const env = {
  ...process.env,
  AUTH_PROVIDER: "vps-google",
  GOOGLE_LOGIN_CLIENT_ID: "e2e-only",
  GOOGLE_LOGIN_CLIENT_SECRET: "e2e-only",
  SESSION_SIGNING_KEY: "e2e0".repeat(16),
  DATABASE_URL: `sqlite://${db}?mode=rwc`,
  PUBLIC_API_URL: "http://127.0.0.1:8797",
  BIND_ADDR: "127.0.0.1:8797",
  OWNER_USER_ID: OWNER,
  CLOUD_DATA_DIR: join(dir, "cloud"),
  ADMIN_WEB_CALLBACK_URL: "http://localhost:3100/api/auth/callback",
  RUST_LOG: process.env.RUST_LOG ?? "warn",
};
// Empty, not unset: the server loads a .env from parent directories, which must not leak in.
for (const key of ["SUPABASE_URL", "SUPABASE_PUBLIC_KEY", "SUPABASE_SECRET_KEY", "SAMPLEVAULT_EXISTING_SCHEMA", "SAMPLEVAULT_OWNER_PILOT", "R9_EXISTING_SCHEMA", "R9_OWNER_PILOT", "STRIPE_SECRET_KEY", "ENABLE_BILLING"]) env[key] = "";

execFileSync(binary, ["--migrate"], { env, cwd: dir, stdio: "inherit" });

const rows = [
  [OWNER, "owner@e2e.invalid", null],
  ["00000000-0000-4000-8000-0000000000e2", "viewer@e2e.invalid", "viewer"],
  ["00000000-0000-4000-8000-0000000000e3", "support@e2e.invalid", "support"],
  ...Array.from({ length: 60 }, (_, i) => [`00000000-0000-4000-9000-${String(i + 1).padStart(12, "0")}`, `listener${String(i + 1).padStart(2, "0")}@e2e.invalid`, null]),
];
const sql = ["BEGIN;"];
rows.forEach(([id, email, role], i) => {
  sql.push(`INSERT INTO users(id,email,status,created_at) VALUES('${id}','${email}','active',${Date.now() - i * 3_600_000});`);
  sql.push(`INSERT INTO wallets(user_id,balance) VALUES('${id}',${i * 5});`);
  if (role) sql.push(`INSERT INTO admin_members(user_id,role,created_by,created_at,updated_at) VALUES('${id}','${role}','${OWNER}',0,0);`);
});
sql.push("INSERT INTO source_jobs(id,kind,payload,state,attempts,next_attempt,error) VALUES('derive-v1:e2e:v1','derive-v1','e2e','failed',3,0,'decoder error (e2e fixture)');");
sql.push("COMMIT;");
execFileSync("sqlite3", [db], { input: sql.join("\n") });
// The sign-in test plays Google's part by issuing a Core ticket straight into this database.
writeFileSync(join(tmpdir(), "r9-admin-e2e-db-path"), db);

const server = spawn(binary, [], { env, cwd: dir, stdio: "inherit" });
for (const signal of ["SIGINT", "SIGTERM"]) process.on(signal, () => server.kill(signal));
server.on("exit", (code) => process.exit(code ?? 0));
