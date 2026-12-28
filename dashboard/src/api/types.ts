// What the console still types by hand beside `schemas.ts` (ADR-0177 decision 6). A wire shape is
// an alias in `schemas.ts` of the generated `generated/admin.d.ts`; what stays here is what the
// document cannot say, each for its reason:
// - `Json`: the console's type for a document the server treats as open (a composed config, one
//   level of the tree), which the document types as `unknown` or `FreeFormJson`.
// - `OtaRollout` and `OtaPlacement`: `GET /admin/config/ota` and `/ota/placement` answer the
//   stored node as `FreeFormJson`, so there is no schema to name.
// Field names match the server's serde structs exactly (ADR-0060). `xtask hand-types` holds the
// count of these to its baseline, which only falls.

import type { AdminRole, CampaignKind } from "./schemas";

// Named in `schemas.ts`; re-exported for the screens that still import them from here.
export type { AdminRole, ETag, SettingPublishOutcome, SettingScope } from "./schemas";

/** An arbitrary JSON document — a composed config, or one level of the config tree. */
export type Json =
  | null
  | boolean
  | number
  | string
  | Json[]
  | { [key: string]: Json };

/** The key `DailyCash.by_drawer` files the store's one drawer under (ADR-0167 decision 5). */
export const STORE_DRAWER = "store";

/** The campaign kinds (ADR-0077) in authoring order, for the form's select. */
export const CAMPAIGN_KINDS: readonly CampaignKind[] = [
  "item_level",
  "combo",
  "bill_level",
  "voucher",
  "manual",
];

/** The roles, in privilege order, for the console's role pickers. */
export const ADMIN_ROLES: readonly AdminRole[] = ["owner", "admin", "ops", "viewer"];

/**
 * One store's fleet row from `GET /admin/fleet` (ADR-0068 slice 3): identity + status joined with
 * liveness, config drift, and relay backlog. `online` and `config_current` are the server's read-time
 * verdicts; the raw instants are Unix ms (or `null` for a store never seen / never configured).
 */

/**
 * A store's currently-published OTA rollout — the `fleet_update` config node — from
 * `GET /admin/config/ota` (ADR-0078, Track O3), or `null` when nothing is published. `halted` is the
 * kill switch; `min_ring` names the slowest ring the rollout has reached.
 */
export interface OtaRollout {
  readonly target_version: string;
  readonly min_ring: string;
  readonly rollout_percent: number;
  readonly signing_key_id: string;
  readonly revoked_key_ids?: readonly string[];
  readonly halted?: boolean;
}

/**
 * A store's OTA placement — the `device_ota` config node — from `GET /admin/config/ota/placement`
 * (ADR-0052), or `null` when the store has never been placed. The rollout says which devices are
 * eligible; the placement says where this store sits. A store with no placement installs nothing.
 *
 * The placement is per store, not per terminal: a config tree is keyed by store and its Device layer
 * is one document its terminals share, so they all take the same ring and bucket (ADR-0052
 * Correction 1).
 */
export interface OtaPlacement {
  readonly ring: string;
  readonly canary_bucket: number;
}

/**
 * QR ordering's one switch (ADR-0160 decision 5): the capability flag the cloud's guest intake and
 * the edge read, off unless a store's configuration turns it on. `qr.enabled` and the QR sales
 * channel follow it. It is offered in the Settings area's QR ordering group, beside the QR
 * guardrails, and nowhere else, so the capability form (the Features group) leaves it out.
 */
export const QR_ORDERING_SWITCH = "qr_ordering_enabled";
