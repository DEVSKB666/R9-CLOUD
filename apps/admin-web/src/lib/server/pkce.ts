import { createHash, randomBytes } from "node:crypto";

/**
 * PKCE pair for the Core API's Google sign-in. The Core only accepts a verifier
 * of 64 hex characters (the same credential format the desktop uses) and stores
 * the challenge as base64url(SHA-256(verifier)).
 */
export function pkcePair(): { verifier: string; challenge: string } {
  const verifier = randomBytes(32).toString("hex");
  const challenge = createHash("sha256").update(verifier).digest("base64url");
  return { verifier, challenge };
}
