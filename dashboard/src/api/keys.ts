// The deployment's keys by fingerprint, never a value (ADR-0280). Owner only. Typed from the
// generated OpenAPI schema (ADR-0177) rather than by hand.

import { requestJson } from "./client";
import type { components } from "./generated/admin";

/** `GET /admin/keys`: every key `cloud.toml` may hold. */
export type KeysView = components["schemas"]["KeysView"];
/** One key: register number, name, fingerprint or `null`, how it is kept, how it rotates. */
export type KeyView = components["schemas"]["KeyView"];

/** Reads the deployment's keys. */
export const listKeys = (): Promise<KeysView> =>
    requestJson<KeysView>("GET", "/admin/keys");
