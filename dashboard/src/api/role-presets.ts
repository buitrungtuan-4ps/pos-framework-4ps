// The role presets a tenant lacks, added as ordinary roles (ADR-0266 decision 3). Typed from the
// generated OpenAPI schema (ADR-0177) rather than by hand.

import { requestJson } from "./client";
import type { components } from "./generated/admin";

/** What `POST /admin/role-presets` answers: the ids written and kept, and the names skipped. */
export type RolePresetsAdded = components["schemas"]["RolePresetsAdded"];

/**
 * Adds to `tenantId` each of the six role presets it lacks, named in `language`. Calling it again
 * writes nothing; a preset whose name a role already has is skipped.
 */
export const addRolePresets = (tenantId: string, language: string): Promise<RolePresetsAdded> =>
  requestJson<RolePresetsAdded>("POST", "/admin/role-presets", { tenant_id: tenantId, language });
