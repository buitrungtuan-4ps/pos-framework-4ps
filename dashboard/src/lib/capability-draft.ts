// The store's one draft of `capabilities` (ADR-0331 decision 1: one draft per store and node), which
// two editors write since step 4.9: the Features group's capability form, and the QR ordering switch
// in the QR ordering group (ADR-0160 decision 5 keeps that flag out of the form). A save replaces the
// draft's whole body, so each editor merges the switches it changed into the flags the draft already
// holds, read just before the save: the QR switch keeps the Features draft's switches, and the
// Features form keeps the QR switch. `PUT /admin/config/capabilities` changes only the flags a body
// names, so a merged draft applies the same as the two drafts would have one after the other.
//
// The read and the save are two requests, so two admins saving at the same moment can still replace
// each other's draft, as ADR-0331's consequences accept; the audit trail keeps both saves.

import { listConfigDrafts, saveNodeDraft } from "../api/config-drafts";
import type { ConfigDraft } from "../api/schemas";
import type { Flags } from "./capability-form";

/** The switches a `capabilities` draft holds, or `null`. */
export function draftFlags(draft: ConfigDraft | undefined): Flags | null {
  const flags = (draft?.body as { flags?: unknown } | undefined)?.flags;
  if (flags === null || typeof flags !== "object" || Array.isArray(flags)) {
    return null;
  }
  return Object.fromEntries(Object.entries(flags).filter((entry): entry is [string, boolean] => typeof entry[1] === "boolean"));
}

/** The draft's switches with `changed` laid over them: a switch named in both takes `changed`'s. */
export function mergedFlags(held: Flags | null, changed: Readonly<Record<string, boolean>>): Record<string, boolean> {
  return { ...held, ...changed };
}

/**
 * Saves `changed` into the store's draft of `capabilities`, keeping every switch the draft already
 * holds that `changed` does not name.
 */
export async function saveCapabilityFlags(
  tenantId: string,
  storeId: string,
  changed: Readonly<Record<string, boolean>>,
): Promise<ConfigDraft> {
  const drafts = await listConfigDrafts(tenantId, storeId);
  const held = draftFlags(drafts.find((draft) => draft.node === "capabilities"));
  return saveNodeDraft(tenantId, storeId, "capabilities", { flags: mergedFlags(held, changed) });
}
