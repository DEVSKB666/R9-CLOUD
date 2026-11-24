import { randomBytes, randomUUID, timingSafeEqual } from "node:crypto";
import { createServer } from "node:http";

const maxSessionBytes = 64 * 1024;

// Lives in the launcher, so Tauri can replace the native process during development.
export async function startDevSession() {
  const secret = randomBytes(32).toString("hex");
  const authorization = Buffer.from(`Bearer ${secret}`);
  let snapshot = { revision: randomUUID(), session: null };
  const server = createServer(async (request, response) => {
    const send = (status, body) => {
      response.writeHead(status, {
        "content-type": "application/json",
        "cache-control": "no-store",
      });
      response.end(body === undefined ? undefined : JSON.stringify(body));
    };
    const provided = Buffer.from(request.headers.authorization ?? "");
    if (request.headers.origin || provided.length !== authorization.length ||
        !timingSafeEqual(provided, authorization)) {
      return send(401);
    }
    if (request.url !== "/session") return send(404);
    if (request.method === "GET") return send(200, snapshot);
    if (request.method === "DELETE") {
      snapshot = { revision: randomUUID(), session: null };
      return send(204);
    }
    if (request.method !== "PUT") return send(405);
    const length = Number(request.headers["content-length"]);
    if (!Number.isSafeInteger(length) || length < 1 || length > maxSessionBytes) return send(413);

    try {
      const chunks = [];
      for await (const chunk of request) chunks.push(chunk);
      const { session, expectedRevision } = JSON.parse(Buffer.concat(chunks));
      if (typeof session?.accessToken !== "string" || !session.accessToken ||
          (session.refreshToken !== null && typeof session.refreshToken !== "string") ||
          !Number.isSafeInteger(session.expiresAt) ||
          typeof session.issuer !== "string" || typeof session.api !== "string") return send(400);
      if (expectedRevision !== null && expectedRevision !== snapshot.revision) return send(409);
      snapshot = { revision: randomUUID(), session };
      return send(204);
    } catch {
      return send(400);
    }
  });
  server.requestTimeout = 5000;
  await new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", resolve);
  });
  server.unref();
  return {
    url: `http://127.0.0.1:${server.address().port}/session`,
    secret,
    close: () => {
      snapshot = { revision: randomUUID(), session: null };
      server.close();
    },
  };
}
