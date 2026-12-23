import { z } from "zod";

/** Mirrors `rbac::Perm` in the Core API. The server is the authority; this only shapes the UI. */
export const PERMS = [
  "admin.read",
  "users.read",
  "users.write",
  "catalog.write",
  "sources.manage",
  "jobs.manage",
  "storage.manage",
  "audit.read",
  "audit.export",
  "settings.write",
  "security.manage",
  "releases.publish",
  "backups.restore",
  "notifications.manage",
  "billing.manage",
  "analytics.read",
] as const;
export type Perm = (typeof PERMS)[number];

export const ROLE_LABELS: Record<string, string> = {
  owner: "Owner",
  administrator: "Administrator",
  content_manager: "Content Manager",
  support: "Support",
  viewer: "Viewer",
};

export const meSchema = z.object({
  userId: z.string(),
  email: z.string(),
  role: z.string(),
  permissions: z.array(z.string()),
  mfa: z.object({ enabled: z.boolean(), verified: z.boolean() }),
  billingEnabled: z.boolean(),
  features: z.object({ plugins: z.boolean(), backups: z.boolean(), analytics: z.boolean(), releases: z.boolean() }).optional(),
  siteName: z.string().optional(),
  branding: z.object({ productName: z.string().optional(), accent: z.string().optional() }).partial().optional(),
});
export type Me = z.infer<typeof meSchema>;

/** Permissions the Core only grants on an MFA-verified session. */
export const MFA_PERMS: Perm[] = ["security.manage", "releases.publish", "backups.restore"];

export function can(me: Me | undefined, perm: Perm): boolean {
  return !!me && me.permissions.includes(perm);
}

/** Has the permission and, when required, a verified MFA session. */
export function canNow(me: Me | undefined, perm: Perm): boolean {
  return can(me, perm) && (!MFA_PERMS.includes(perm) || !!me?.mfa.verified);
}
