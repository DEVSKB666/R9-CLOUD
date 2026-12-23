import { execFileSync } from "node:child_process";
import { createHash, createHmac, randomBytes } from "node:crypto";
import { readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test, type BrowserContext, type Page } from "@playwright/test";
import { seal, unseal } from "../src/lib/server/seal";
import { CORE_URL, CUSTOMERS, OWNER, SESSION_SECRET, SIGNING_KEY_HEX, SUPPORT, VIEWER, WEB_URL } from "./env";

/** An access token exactly as the Core issues it (HS256, 2 h so no refresh is needed). */
function accessToken(user: { id: string; email: string }): string {
  const b64 = (v: unknown) => Buffer.from(JSON.stringify(v)).toString("base64url");
  const head = b64({ alg: "HS256", typ: "JWT" });
  const body = b64({ sub: user.id, iss: CORE_URL, aud: "samplevault", exp: Math.floor(Date.now() / 1000) + 7200, email: user.email, role: "authenticated", amr: "pwd" });
  const sig = createHmac("sha256", Buffer.from(SIGNING_KEY_HEX, "hex")).update(`${head}.${body}`).digest("base64url");
  return `${head}.${body}.${sig}`;
}

/** The sealed session cookie the BFF writes after Google sign-in. */
async function signIn(context: BrowserContext, user: { id: string; email: string }) {
  const session = { access: accessToken(user), refresh: "e2e-unused-refresh-token", accessExpiresAt: Date.now() + 7_000_000, createdAt: Date.now() };
  await context.addCookies([{ name: "r9a_session", value: seal(SESSION_SECRET, session, "session"), url: WEB_URL, httpOnly: true, sameSite: "Strict" }]);
}

const EMOJI = /\p{Extended_Pictographic}/u;
const ROUTES = ["/", "/library", "/packs", "/files", "/sources", "/plugins", "/jobs", "/server", "/monitoring", "/storage", "/backups", "/releases", "/analytics", "/audit", "/users", "/security", "/notifications", "/settings"];

function collectErrors(page: Page) {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  return errors;
}

test("Google sign-in completes through the real Core exchange", async ({ page, context, request }) => {
  // 1. Start sign-in: the BFF asks the Core for the Google URL and keeps PKCE in a sealed cookie.
  const start = await request.get("/api/auth/login?next=%2Fusers", { maxRedirects: 0 });
  expect(start.status()).toBe(303);
  expect(start.headers().location).toMatch(/^https:\/\/accounts\.google\.com\//);
  const flowCookie = start.headersArray().find((h) => h.name.toLowerCase() === "set-cookie" && h.value.startsWith("r9a_flow="))!.value.split(";")[0]!.slice("r9a_flow=".length);
  const flow = unseal<{ verifier: string }>(SESSION_SECRET, flowCookie, "flow")!;
  // 2. Play Google + the Core callback: the Core hands back a one-time ticket bound to our challenge.
  const ticket = randomBytes(32).toString("hex");
  const challenge = createHash("sha256").update(flow.verifier).digest("base64url");
  const db = readFileSync(join(tmpdir(), "r9-admin-e2e-db-path"), "utf8");
  execFileSync("sqlite3", [db], {
    input: `INSERT INTO login_tickets(ticket_hash,desktop_challenge,user_id,expires_at,client_kind) VALUES('${createHash("sha256").update(ticket).digest("hex")}','${challenge}','${OWNER.id}',${Math.floor(Date.now() / 1000) + 60},'admin-web');`,
  });
  // 3. Return to the BFF callback: it must redeem the ticket with the Core and open a session.
  await context.addCookies([{ name: "r9a_flow", value: flowCookie, url: WEB_URL, httpOnly: true, sameSite: "Lax" }]);
  await page.goto(`/api/auth/callback?code=${ticket}`);
  await expect(page).toHaveURL(/\/users$/);
  await expect(page.locator("main h1")).toBeVisible();
});

test("signed-out visitors land on the sign-in page", async ({ page }) => {
  await page.goto("/users?q=x");
  await expect(page).toHaveURL(/\/login\?next=%2Fusers%3Fq%3Dx/);
  await expect(page.getByRole("link", { name: /Google/ })).toBeVisible();
  expect(await page.locator("body").innerText()).not.toMatch(EMOJI);
});

test("the Owner can open every module without crashes or emoji", async ({ page, context }) => {
  await signIn(context, OWNER);
  const errors = collectErrors(page);
  for (const route of ROUTES) {
    await page.goto(route);
    await expect(page.locator("main h1")).toBeVisible();
    // The realtime stream keeps a connection open, so wait for data instead of network idle.
    await expect(page.locator(".animate-pulse")).toHaveCount(0, { timeout: 15_000 });
    const text = await page.locator("body").innerText();
    expect(text, `emoji on ${route}`).not.toMatch(EMOJI);
    expect(text, `crash boundary on ${route}`).not.toMatch(/ส่วน .+ แสดงผลไม่ได้/);
  }
  expect(errors).toEqual([]);
});

test("users: search, paginate and open an account", async ({ page, context }) => {
  await signIn(context, OWNER);
  await page.goto("/users");
  await expect(page.getByText(`จาก ${CUSTOMERS.length + 3}`)).toBeVisible();
  await page.getByRole("button", { name: "ถัดไป" }).click();
  await expect(page).toHaveURL(/offset=50/);
  const search = page.getByLabel("ค้นหาผู้ใช้");
  await search.fill("listener07");
  await search.press("Enter");
  await expect(page.getByRole("row")).toHaveCount(2);
  await page.getByText("listener07@e2e.invalid").click();
  await expect(page.getByRole("dialog")).toContainText("listener07@e2e.invalid");
  await expect(page.getByRole("dialog")).toContainText("ผู้ใช้ทั่วไป");
});

test("admin can create a draft pack and browse saved files", async ({ page, context }) => {
  await signIn(context, OWNER);
  await page.goto("/packs");
  await page.getByRole("button", { name: "สร้างแพ็ก", exact: true }).click();
  const create = page.getByRole("dialog", { name: "สร้าง Sample Pack" });
  await create.getByLabel("ชื่อแพ็ก").fill("E2E Draft Pack");
  await create.getByLabel("รายละเอียด").fill("Initial description");
  await create.getByRole("button", { name: "สร้างฉบับร่าง" }).click();
  const edit = page.getByRole("dialog", { name: "E2E Draft Pack" });
  await expect(edit.getByLabel("รายละเอียด")).toHaveValue("Initial description");
  await edit.getByLabel("รายละเอียด").fill("Revised description");
  await edit.getByRole("button", { name: "บันทึก", exact: true }).click();
  await expect(page.getByText("บันทึกแพ็กแล้ว")).toBeVisible();

  await page.goto("/files");
  await expect(page.getByRole("heading", { name: "คลังไฟล์" })).toBeVisible();
  await expect(page.getByText("ยังไม่มีปกในคลัง")).toBeVisible();
  await page.getByRole("tab", { name: "เสียงที่อัปโหลด" }).click();
  await expect(page.getByText("ยังไม่มีไฟล์เสียงที่อัปโหลดโดยตรง")).toBeVisible();
});

test("a viewer reads but cannot write, and sees no write controls", async ({ page, context }) => {
  await signIn(context, VIEWER);
  await page.goto("/settings");
  await expect(page.getByText("บทบาทของคุณดูได้อย่างเดียว")).toBeVisible();
  await expect(page.getByRole("button", { name: "บันทึก" })).toHaveCount(0);
  await page.goto("/server");
  await expect(page.getByText("ดูได้อย่างเดียว เฉพาะ Owner สั่งเปิด ปิด หรือรีสตาร์ตได้")).toBeVisible();
  await expect(page.getByRole("button", { name: /รีสตาร์ต|^ปิด / })).toHaveCount(0);
  await page.goto("/users");
  await expect(page.getByText("ไม่มีสิทธิ์")).toBeVisible();
  // The Core itself refuses, whatever the UI shows.
  const status = await page.evaluate(async () => {
    const csrf = (await (await fetch("/api/session")).json()) as { csrf: string };
    const r = await fetch("/api/core/v1/admin/settings/maintenance", { method: "PUT", headers: { "content-type": "application/json", "x-csrf-token": csrf.csrf }, body: JSON.stringify({ value: { enabled: true, message: "" }, reason: "viewer should not be able to do this" }) });
    return r.status;
  });
  expect(status).toBe(403);
});

test("mutations need the CSRF token", async ({ page, context }) => {
  await signIn(context, OWNER);
  await page.goto("/");
  const statuses = await page.evaluate(async () => {
    const without = await fetch("/api/core/v1/admin/notifications/read", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ all: true }) });
    const wrong = await fetch("/api/core/v1/admin/notifications/read", { method: "POST", headers: { "content-type": "application/json", "x-csrf-token": "x".repeat(32) }, body: JSON.stringify({ all: true }) });
    return [without.status, wrong.status];
  });
  expect(statuses).toEqual([403, 403]);
});

test("an audited change reaches another open tab in realtime", async ({ browser }) => {
  const context = await browser.newContext();
  await signIn(context, OWNER);
  const audit = await context.newPage();
  await audit.goto("/audit?days=1");
  await expect(audit.locator("main h1")).toHaveText("Audit Logs");

  const settings = await context.newPage();
  await settings.goto("/settings?section=app");
  const panel = settings.locator("section, div").filter({ has: settings.getByRole("heading", { name: "ปิดปรับปรุง" }) }).first();
  await settings.getByLabel("ข้อความถึงผู้ใช้").fill("ปิดปรับปรุงทดสอบ e2e");
  await panel.getByRole("button", { name: "บันทึก" }).first().click();
  const dialog = settings.getByRole("dialog");
  await dialog.getByRole("textbox").first().fill("end-to-end realtime check");
  await dialog.getByRole("button", { name: "บันทึก" }).click();
  await expect(settings.getByText("บันทึก ปิดปรับปรุง แล้ว")).toBeVisible();

  // No reload: the audit tab learns about the change from the SSE stream.
  await expect(audit.getByText("end-to-end realtime check")).toBeVisible({ timeout: 20_000 });
  await context.close();
});

test("support can suspend a customer with a reason, and it is audited", async ({ page, context }) => {
  await signIn(context, SUPPORT);
  await page.goto("/users?q=listener12");
  await page.getByText("listener12@e2e.invalid").click();
  await page.getByRole("dialog").getByRole("button", { name: "ระงับบัญชี" }).click();
  const confirm = page.getByRole("dialog").filter({ hasText: "ระงับบัญชี" }).last();
  await confirm.getByRole("textbox").first().fill("repeated abuse reports (e2e)");
  await confirm.getByRole("button", { name: "ระงับบัญชี" }).click();
  await expect(page.getByText("เปลี่ยนสถานะแล้ว")).toBeVisible();
  const audit = await page.evaluate(async () => (await fetch("/api/core/v1/admin/audit?action=account.status")).json() as Promise<{ events: { reason: string }[] }>);
  expect(audit.events.some((e) => e.reason === "repeated abuse reports (e2e)")).toBe(true);
});

test("phone layout keeps navigation reachable", async ({ browser }) => {
  const context = await browser.newContext({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true });
  await signIn(context, OWNER);
  const page = await context.newPage();
  await page.goto("/jobs");
  await expect(page.locator("main h1")).toBeVisible();
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  expect(overflow).toBeLessThanOrEqual(1);
  await page.getByRole("button", { name: /เมนู/ }).click();
  await page.getByRole("link", { name: "Monitoring" }).click();
  await expect(page).toHaveURL(/\/monitoring/);
  await context.close();
});

test("no page scrolls sideways at phone, tablet, laptop or desktop widths", async ({ browser }) => {
  for (const width of [390, 768, 1024, 1440]) {
    const context = await browser.newContext({ viewport: { width, height: 900 } });
    await signIn(context, OWNER);
    const page = await context.newPage();
    for (const route of ROUTES) {
      await page.goto(route);
      await expect(page.locator("main h1")).toBeVisible();
      await expect(page.locator(".animate-pulse")).toHaveCount(0, { timeout: 15_000 });
      const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
      expect(overflow, `${route} at ${width}px`).toBeLessThanOrEqual(1);
    }
    await context.close();
  }
});
