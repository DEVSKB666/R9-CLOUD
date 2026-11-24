import assert from "node:assert/strict";
import test from "node:test";
import { startDevSession } from "./dev-session.mjs";

test("native reload reuses the session and a stale refresh cannot undo logout", async t => {
  const broker = await startDevSession();
  t.after(broker.close);

  const call = (method, body, extraHeaders) => fetch(broker.url, {
    method,
    headers: { authorization: `Bearer ${broker.secret}`, ...extraHeaders },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  assert.equal((await fetch(broker.url)).status, 401);
  assert.equal((await call("GET", undefined, { origin: "http://127.0.0.1:1420" })).status, 401);
  assert.equal((await (await call("GET")).json()).session, null);

  const session = {
    accessToken: "example-access",
    refreshToken: "example-refresh",
    expiresAt: 123,
    issuer: "https://issuer.example",
    api: "http://127.0.0.1:8787",
  };
  assert.equal((await call("PUT", { session, expectedRevision: null })).status, 204);
  const afterReload = await (await call("GET")).json();
  assert.deepEqual(afterReload.session, session);
  assert.equal((await call("DELETE")).status, 204);
  assert.equal((await call("PUT", { session, expectedRevision: afterReload.revision })).status, 409);
  assert.equal((await (await call("GET")).json()).session, null);
});
