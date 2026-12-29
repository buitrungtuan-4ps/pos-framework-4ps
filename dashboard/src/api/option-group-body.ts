// What the console sends for an option group. Apart from the group's draft (`lib/option-groups.ts`): the
// client is in the console's first load, and pulled the whole editor's rules in with these.

import type { GroupFields } from "../lib/option-groups";

/**
 * A group's ADR-0291 fields as the editor writes them. Each one left out keeps what the group had, so
 * a rename or an archive that sends none of them keeps its prices and overrides.
 */
export type OptionLinkFields = Pick<
  GroupFields,
  "pricingMode" | "split" | "kitchenOnly" | "options" | "assignments"
>;

/** The wire body for the ADR-0291 fields that are present. */
export function optionLinkBody(fields: Partial<OptionLinkFields>): Record<string, unknown> {
  return {
    ...(fields.pricingMode === undefined ? {} : { pricing_mode: fields.pricingMode }),
    ...(fields.split === undefined ? {} : { split: fields.split }),
    ...(fields.kitchenOnly === undefined ? {} : { kitchen_only: fields.kitchenOnly }),
    ...(fields.options === undefined ? {} : { options: fields.options }),
    ...(fields.assignments === undefined ? {} : { assignments: fields.assignments }),
  };
}

/** What the create and update routes take: the rule and legacy lists, and any ADR-0291 fields. */
export type GroupWriteFields = Pick<
  GroupFields,
  "name" | "minSelect" | "maxSelect" | "memberItemIds" | "attachedItemIds"
> &
  Partial<OptionLinkFields>;

/** The body `POST /admin/catalog/modifier-groups` takes, which a drafts quote takes too (#1650). */
export function modifierGroupBody(tenantId: string, fields: GroupWriteFields): Record<string, unknown> {
  return {
    tenant_id: tenantId,
    name: fields.name,
    min_select: fields.minSelect,
    max_select: fields.maxSelect,
    member_item_ids: fields.memberItemIds,
    attached_item_ids: fields.attachedItemIds,
    ...optionLinkBody(fields),
  };
}
