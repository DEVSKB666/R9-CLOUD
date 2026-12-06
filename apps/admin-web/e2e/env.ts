// Shared, test-only constants for the end-to-end run. Nothing here is a deployment value.
export const CORE_PORT = 8797;
export const WEB_PORT = 3100;
export const CORE_URL = `http://127.0.0.1:${CORE_PORT}`;
export const WEB_URL = `http://localhost:${WEB_PORT}`;
export const SIGNING_KEY_HEX = "e2e0".repeat(16);
export const SESSION_SECRET = "e2e-only-session-secret-0123456789abcdef";

export const OWNER = { id: "00000000-0000-4000-8000-0000000000e1", email: "owner@e2e.invalid" };
export const VIEWER = { id: "00000000-0000-4000-8000-0000000000e2", email: "viewer@e2e.invalid" };
export const SUPPORT = { id: "00000000-0000-4000-8000-0000000000e3", email: "support@e2e.invalid" };
export const CUSTOMERS = Array.from({ length: 60 }, (_, i) => ({
  id: `00000000-0000-4000-9000-${String(i + 1).padStart(12, "0")}`,
  email: `listener${String(i + 1).padStart(2, "0")}@e2e.invalid`,
}));
