import { createHash } from "node:crypto";
import { describe, expect, it, vi } from "vitest";

vi.mock("server-only", () => ({}));
const { pkcePair } = await import("./pkce");

// Mirrors crates/server/src/vps_auth.rs: valid_credential() and challenge(), and
// the length check in start(). A verifier the Core rejects makes every web
// sign-in fail with "expired".
describe("pkcePair", () => {
  it("makes a verifier the Core accepts and the challenge it stores", () => {
    const { verifier, challenge } = pkcePair();
    expect(verifier).toMatch(/^[0-9a-f]{64}$/);
    expect(challenge).toHaveLength(43);
    expect(Buffer.from(challenge, "base64url")).toHaveLength(32);
    expect(challenge).toBe(createHash("sha256").update(verifier).digest("base64url"));
  });

  it("never repeats", () => {
    expect(pkcePair().verifier).not.toBe(pkcePair().verifier);
  });
});
