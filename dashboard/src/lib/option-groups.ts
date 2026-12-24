// Option groups ([ADR-0291](../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)):
// what the option-group editor needs that is not drawing.
//
// - **The form a group is edited in.** A draft holds the group's rule, its options (each with a price
//   mode, preselection and a quantity limit) and its item assignments (each with that item's own
//   minimum, maximum and per-option overrides). `draftFromGroup` reads a stored group, including one
//   authored before ADR-0291, whose options and attachments are its legacy id lists;
//   `fieldsFromDraft` turns a draft back into the body `/admin/catalog/modifier-groups` takes. The
//   order of the rows is the order the operator dragged them into: `sort` is the row's index.
// - **What it comes to** is not reckoned here: POS Cloud prices the draft through `pos-core`
//   (`POST /admin/catalog/quote/drafts`, `./draft-quote.ts`), so the console carries no copy of the
//   arithmetic.
// - **A signed amount and a percentage, typed as text.** `ITEM_PLUS_AMOUNT` may take money off and
//   `ITEM_PLUS_PERCENT` is kept in basis points, read digit by digit so no float holds a price
//   (AGENTS.md §2).
//
// Nothing here is personal data: catalog ids, names and figures.

import type { ModifierGroup } from "../api/schemas";
import type { MessageKey } from "../i18n";

/** The option price modes the editor offers, in the order it offers them (ADR-0291 decision 3). */
export const OPTION_PRICE_MODES = [
  "OPTION_PRICE_MODE_INHERIT",
  "OPTION_PRICE_MODE_FIXED",
  "OPTION_PRICE_MODE_ITEM_PLUS_AMOUNT",
  "OPTION_PRICE_MODE_ITEM_PLUS_PERCENT",
  "OPTION_PRICE_MODE_FREE",
] as const;

/** One of [`OPTION_PRICE_MODES`]. */
export type OptionPriceMode = (typeof OPTION_PRICE_MODES)[number];

/** How a group's choices add up (ADR-0291 decision 7). */
export const GROUP_PRICING_MODES = [
  "GROUP_PRICING_MODE_SUM",
  "GROUP_PRICING_MODE_MAX",
  "GROUP_PRICING_MODE_AVERAGE_ROUND_UP",
] as const;

/** One of [`GROUP_PRICING_MODES`]. */
export type GroupPricingMode = (typeof GROUP_PRICING_MODES)[number];

/** Each price mode's label key. */
export const OPTION_PRICE_MODE_LABEL: Readonly<Record<OptionPriceMode, MessageKey>> = {
  OPTION_PRICE_MODE_INHERIT: "optionGroups.mode.INHERIT",
  OPTION_PRICE_MODE_FIXED: "optionGroups.mode.FIXED",
  OPTION_PRICE_MODE_ITEM_PLUS_AMOUNT: "optionGroups.mode.ITEM_PLUS_AMOUNT",
  OPTION_PRICE_MODE_ITEM_PLUS_PERCENT: "optionGroups.mode.ITEM_PLUS_PERCENT",
  OPTION_PRICE_MODE_FREE: "optionGroups.mode.FREE",
};

/** Each group pricing mode's label key. */
export const GROUP_PRICING_MODE_LABEL: Readonly<Record<GroupPricingMode, MessageKey>> = {
  GROUP_PRICING_MODE_SUM: "optionGroups.pricing.SUM",
  GROUP_PRICING_MODE_MAX: "optionGroups.pricing.MAX",
  GROUP_PRICING_MODE_AVERAGE_ROUND_UP: "optionGroups.pricing.AVERAGE_ROUND_UP",
};

/** The most of one option a line may take (`MAX_OPTION_QUANTITY` in the cloud). */
export const MAX_OPTION_QUANTITY = 99;

/** The largest share `ITEM_PLUS_PERCENT` may add or take, in basis points (`MAX_PRICE_BPS`). */
export const MAX_PRICE_BPS = 100_000;

/** A price mode and the one figure it takes, if any. */
export interface PricingDraft {
  readonly mode: OptionPriceMode;
  /** Minor units, signed, for `FIXED` (zero or more) and `ITEM_PLUS_AMOUNT`. */
  readonly amount: number | null;
  /** Basis points, signed, for `ITEM_PLUS_PERCENT`. */
  readonly bps: number | null;
}

/** One option row as the editor holds it. */
export interface OptionDraft extends PricingDraft {
  readonly menuItemId: string;
  readonly preselected: boolean;
  readonly maxQuantity: number;
}

/** One item's override of one option; `mode` and `preselected` are `null` when it keeps the option's. */
export interface OverrideDraft {
  readonly menuItemId: string;
  readonly mode: OptionPriceMode | null;
  readonly amount: number | null;
  readonly bps: number | null;
  readonly preselected: boolean | null;
}

/** One item the group is attached to; `null` keeps the group's own rule. */
export interface AssignmentDraft {
  readonly menuItemId: string;
  readonly minSelect: number | null;
  readonly maxSelect: number | null;
  readonly sort: number;
  readonly overrides: readonly OverrideDraft[];
}

/** A whole group as the editor holds it. */
export interface GroupDraft {
  readonly name: string;
  readonly minSelect: number | null;
  readonly maxSelect: number | null;
  readonly pricingMode: GroupPricingMode;
  readonly split: boolean;
  readonly kitchenOnly: boolean;
  readonly options: readonly OptionDraft[];
  readonly assignments: readonly AssignmentDraft[];
}

/** The body fields the create and update routes take for a group's ADR-0291 data. */
export interface GroupFields {
  name: string;
  minSelect: number;
  maxSelect: number;
  memberItemIds: string[];
  attachedItemIds: string[];
  pricingMode: GroupPricingMode;
  split: boolean;
  kitchenOnly: boolean;
  options: {
    menu_item_id: string;
    price_mode: OptionPriceMode;
    price_amount?: number;
    price_bps?: number;
    preselected: boolean;
    max_quantity: number;
    sort: number;
  }[];
  assignments: {
    menu_item_id: string;
    min_select?: number;
    max_select?: number;
    sort: number;
    option_overrides: {
      menu_item_id: string;
      price_mode?: OptionPriceMode;
      price_amount?: number;
      price_bps?: number;
      preselected?: boolean;
    }[];
  }[];
}

/** A known price mode, `UNSPECIFIED` and one a newer cloud sent read as `INHERIT`. */
export function priceModeOf(token: string | null | undefined): OptionPriceMode {
  return (OPTION_PRICE_MODES as readonly string[]).includes(token ?? "")
    ? (token as OptionPriceMode)
    : "OPTION_PRICE_MODE_INHERIT";
}

/** A known group pricing mode, `UNSPECIFIED` read as `SUM`. */
export function groupPricingModeOf(token: string | null | undefined): GroupPricingMode {
  return (GROUP_PRICING_MODES as readonly string[]).includes(token ?? "")
    ? (token as GroupPricingMode)
    : "GROUP_PRICING_MODE_SUM";
}

/** Whether `mode` takes an amount, a percentage, or nothing. */
export function priceFigure(mode: OptionPriceMode): "amount" | "percent" | "none" {
  switch (mode) {
    case "OPTION_PRICE_MODE_FIXED":
    case "OPTION_PRICE_MODE_ITEM_PLUS_AMOUNT":
      return "amount";
    case "OPTION_PRICE_MODE_ITEM_PLUS_PERCENT":
      return "percent";
    default:
      return "none";
  }
}

/** A new group: optional, one choice at most, summed. */
export function newGroupDraft(): GroupDraft {
  return {
    name: "",
    minSelect: 0,
    maxSelect: 1,
    pricingMode: "GROUP_PRICING_MODE_SUM",
    split: false,
    kitchenOnly: false,
    options: [],
    assignments: [],
  };
}

/** A new option row for `menuItemId`, priced as its item is. */
export function newOption(menuItemId: string): OptionDraft {
  return {
    menuItemId,
    mode: "OPTION_PRICE_MODE_INHERIT",
    amount: null,
    bps: null,
    preselected: false,
    maxQuantity: 1,
  };
}

/** A new assignment of the group to `menuItemId`, with no override. */
export function newAssignment(menuItemId: string): AssignmentDraft {
  return { menuItemId, minSelect: null, maxSelect: null, sort: 0, overrides: [] };
}

const bySortThenId = <T extends { sort?: number; menu_item_id: string }>(a: T, b: T): number =>
  (a.sort ?? 0) - (b.sort ?? 0) || (a.menu_item_id < b.menu_item_id ? -1 : a.menu_item_id > b.menu_item_id ? 1 : 0);

/**
 * A stored group as the editor holds it. A group authored before ADR-0291 has no option rows: its
 * members become inheriting options in member order and its attachments plain assignments, which is
 * exactly what the cloud reads them as (`effective_options`, `effective_assignments`).
 */
export function draftFromGroup(group: ModifierGroup): GroupDraft {
  const options: OptionDraft[] =
    group.options.length > 0
      ? [...group.options].sort(bySortThenId).map((option) => ({
          menuItemId: option.menu_item_id,
          mode: priceModeOf(option.price_mode),
          amount: option.price_amount ?? null,
          bps: option.price_bps ?? null,
          preselected: option.preselected ?? false,
          maxQuantity: option.max_quantity ?? 1,
        }))
      : group.member_item_ids.map(newOption);
  const assignments: AssignmentDraft[] =
    group.assignments.length > 0
      ? group.assignments.map((assignment) => ({
          menuItemId: assignment.menu_item_id,
          minSelect: assignment.min_select ?? null,
          maxSelect: assignment.max_select ?? null,
          sort: assignment.sort ?? 0,
          overrides: (assignment.option_overrides ?? []).map((over) => ({
            menuItemId: over.menu_item_id,
            mode: over.price_mode === undefined ? null : priceModeOf(over.price_mode),
            amount: over.price_amount ?? null,
            bps: over.price_bps ?? null,
            preselected: over.preselected ?? null,
          })),
        }))
      : group.attached_item_ids.map(newAssignment);
  return {
    name: group.name,
    minSelect: group.min_select,
    maxSelect: group.max_select,
    pricingMode: groupPricingModeOf(group.pricing_mode),
    split: group.split,
    kitchenOnly: group.kitchen_only,
    options,
    assignments,
  };
}

/** The figure `mode` takes from `pricing`, and nothing else, so the cloud never sees a stray field. */
function priceFields(pricing: PricingDraft): { price_amount?: number; price_bps?: number } {
  switch (priceFigure(pricing.mode)) {
    case "amount":
      return { price_amount: pricing.amount ?? 0 };
    case "percent":
      return { price_bps: pricing.bps ?? 0 };
    default:
      return {};
  }
}

/** Whether an override changes anything. One that does not is not sent. */
export function overrideIsSet(over: OverrideDraft): boolean {
  return over.mode !== null || over.preselected !== null;
}

/** A draft as the body the routes take; each row's `sort` is its place in the list. */
export function fieldsFromDraft(draft: GroupDraft): GroupFields {
  return {
    name: draft.name.trim(),
    minSelect: draft.minSelect ?? 0,
    maxSelect: draft.maxSelect ?? 0,
    memberItemIds: draft.options.map((option) => option.menuItemId),
    attachedItemIds: draft.assignments.map((assignment) => assignment.menuItemId),
    pricingMode: draft.pricingMode,
    split: draft.split,
    kitchenOnly: draft.kitchenOnly,
    options: draft.options.map((option, sort) => ({
      menu_item_id: option.menuItemId,
      price_mode: option.mode,
      ...priceFields(option),
      preselected: option.preselected,
      max_quantity: option.maxQuantity,
      sort,
    })),
    assignments: draft.assignments.map((assignment) => ({
      menu_item_id: assignment.menuItemId,
      ...(assignment.minSelect === null ? {} : { min_select: assignment.minSelect }),
      ...(assignment.maxSelect === null ? {} : { max_select: assignment.maxSelect }),
      sort: assignment.sort,
      option_overrides: assignment.overrides
        .filter(
          (over) =>
            overrideIsSet(over) &&
            draft.options.some((option) => option.menuItemId === over.menuItemId),
        )
        .map((over) => ({
          menu_item_id: over.menuItemId,
          ...(over.mode === null
            ? {}
            : { price_mode: over.mode, ...priceFields({ mode: over.mode, amount: over.amount, bps: over.bps }) }),
          ...(over.preselected === null ? {} : { preselected: over.preselected }),
        })),
    })),
  };
}

/** What stops a draft from saving, with the row it is on; the cloud's 422 is the final word. */
export type DraftGap =
  | { readonly key: "catalog.nameRequired" }
  | { readonly key: "catalog.groupRuleInvalid" }
  | { readonly key: "optionGroups.gap.quantity"; readonly index: number }
  | { readonly key: "optionGroups.gap.figure"; readonly index: number }
  | { readonly key: "optionGroups.gap.itemRule"; readonly index: number };

const wholeAtLeast = (value: number | null, floor: number): value is number =>
  value !== null && Number.isInteger(value) && value >= floor;

function figureGap(pricing: PricingDraft): boolean {
  switch (priceFigure(pricing.mode)) {
    case "amount":
      return (
        pricing.amount === null ||
        !Number.isSafeInteger(pricing.amount) ||
        (pricing.mode === "OPTION_PRICE_MODE_FIXED" && pricing.amount < 0)
      );
    case "percent":
      return (
        pricing.bps === null || !Number.isInteger(pricing.bps) || Math.abs(pricing.bps) > MAX_PRICE_BPS
      );
    default:
      return false;
  }
}

/** The first thing in `draft` the cloud would refuse, or `null`. */
export function draftGap(draft: GroupDraft): DraftGap | null {
  if (draft.name.trim() === "") {
    return { key: "catalog.nameRequired" };
  }
  if (
    !wholeAtLeast(draft.minSelect, 0) ||
    !wholeAtLeast(draft.maxSelect, 0) ||
    draft.maxSelect < draft.minSelect
  ) {
    return { key: "catalog.groupRuleInvalid" };
  }
  for (const [index, option] of draft.options.entries()) {
    if (!wholeAtLeast(option.maxQuantity, 1) || option.maxQuantity > MAX_OPTION_QUANTITY) {
      return { key: "optionGroups.gap.quantity", index };
    }
    if (figureGap(option)) {
      return { key: "optionGroups.gap.figure", index };
    }
  }
  for (const [index, assignment] of draft.assignments.entries()) {
    const min = assignment.minSelect ?? draft.minSelect;
    const max = assignment.maxSelect ?? draft.maxSelect;
    if (!wholeAtLeast(min, 0) || !wholeAtLeast(max, 0) || min > max) {
      return { key: "optionGroups.gap.itemRule", index };
    }
    if (assignment.overrides.some((over) => over.mode !== null && figureGap({ ...over, mode: over.mode }))) {
      return { key: "optionGroups.gap.figure", index };
    }
  }
  return null;
}

/** `list` with the row at `from` moved to `to`, the others keeping their order. */
export function moveRow<T>(list: readonly T[], from: number, to: number): T[] {
  const next = [...list];
  if (from < 0 || from >= next.length || to < 0 || to >= next.length) {
    return next;
  }
  const [moved] = next.splice(from, 1);
  if (moved !== undefined) {
    next.splice(to, 0, moved);
  }
  return next;
}

/** A percentage as typed, `15`, `-10` or `2.5`, in basis points; `null` when it is not one. */
export function bpsFromPercent(typed: string): number | null {
  const text = typed.trim().replace(",", ".").replace("−", "-");
  const match = /^([+-]?)(\d{1,4})(?:\.(\d{1,2}))?$/.exec(text);
  if (match === null) {
    return null;
  }
  const magnitude =
    Number.parseInt(match[2] ?? "0", 10) * 100 + Number.parseInt((match[3] ?? "").padEnd(2, "0"), 10);
  if (magnitude > MAX_PRICE_BPS) {
    return null;
  }
  return match[1] === "-" ? -magnitude : magnitude;
}

/** Basis points as the percentage the operator typed: `1500` is `15`, `-250` is `-2.5`. */
export function percentFromBps(bps: number): string {
  const sign = bps < 0 ? "-" : "";
  const magnitude = Math.abs(bps);
  const whole = Math.trunc(magnitude / 100);
  const fraction = magnitude % 100;
  return fraction === 0
    ? `${sign}${whole}`
    : `${sign}${whole}.${String(fraction).padStart(2, "0").replace(/0$/, "")}`;
}

/** A signed amount as typed, through `parse` for its magnitude: `-5000` takes 5,000 off. */
export function signedAmount(typed: string, parse: (text: string) => number | null): number | null {
  const text = typed.trim().replace("−", "-");
  const negative = text.startsWith("-");
  const magnitude = parse(negative || text.startsWith("+") ? text.slice(1) : text);
  return magnitude === null ? null : negative ? -magnitude : magnitude;
}

/**
 * The active groups attached to `itemId`, in the order the till shows them: by the assignment's
 * sort, then by group id (ADR-0291 decision 9).
 */
export function groupsOnItem(groups: readonly ModifierGroup[], itemId: string): ModifierGroup[] {
  const placed = groups.flatMap((group) => {
    const assignment = draftFromGroup(group).assignments.find((row) => row.menuItemId === itemId);
    return group.status === "archived" || assignment === undefined ? [] : [{ group, sort: assignment.sort }];
  });
  placed.sort(
    (a, b) =>
      a.sort - b.sort ||
      (a.group.modifier_group_id < b.group.modifier_group_id
        ? -1
        : a.group.modifier_group_id > b.group.modifier_group_id
          ? 1
          : 0),
  );
  return placed.map((entry) => entry.group);
}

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

/** `rows` with the row for `menuItemId` patched, the others as they were. */
export function replaceRow<T extends { readonly menuItemId: string }>(
  rows: readonly T[],
  menuItemId: string,
  patch: Partial<T>,
): T[] {
  return rows.map((row) => (row.menuItemId === menuItemId ? { ...row, ...patch } : row));
}

/** `assignment`'s override of `optionId`, or one that keeps everything the option's. */
export function overrideOf(assignment: AssignmentDraft, optionId: string): OverrideDraft {
  return (
    assignment.overrides.find((over) => over.menuItemId === optionId) ?? {
      menuItemId: optionId,
      mode: null,
      amount: null,
      bps: null,
      preselected: null,
    }
  );
}

/** `assignment` with its override of `optionId` patched. */
export function withOverride(
  assignment: AssignmentDraft,
  optionId: string,
  patch: Partial<OverrideDraft>,
): AssignmentDraft {
  const next = { ...overrideOf(assignment, optionId), ...patch };
  return {
    ...assignment,
    overrides: [...assignment.overrides.filter((over) => over.menuItemId !== optionId), next],
  };
}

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

/**
 * The permission an option price that takes money off needs, beside `console.catalog.manage`
 * ([ADR-0301](../../../docs/adr/0301-an-option-price-that-takes-money-off-needs-its-own-permission.md)).
 */
export const NEGATIVE_OPTION_PRICE_PERMISSION = "console.catalog.negative_option_price";

/** Whether `pricing` takes money off: item + a negative amount, or item + a negative percent. */
export function takesMoneyOff(pricing: PricingDraft): boolean {
  switch (pricing.mode) {
    case "OPTION_PRICE_MODE_ITEM_PLUS_AMOUNT":
      return (pricing.amount ?? 0) < 0;
    case "OPTION_PRICE_MODE_ITEM_PLUS_PERCENT":
      return (pricing.bps ?? 0) < 0;
    default:
      return false;
  }
}

/**
 * Each figure of `draft` that takes money off, keyed by where it is and what it is, as the cloud
 * compares them: on an option, or on one item's override of it. An override with no mode of its
 * own sends no figure (`fieldsFromDraft`), so only one with its own mode counts.
 */
function negativeFigures(draft: GroupDraft): Set<string> {
  const figures = new Set<string>();
  const figure = (pricing: PricingDraft) => `${pricing.mode}:${pricing.amount ?? ""}:${pricing.bps ?? ""}`;
  for (const option of draft.options) {
    if (takesMoneyOff(option)) {
      figures.add(`option:${option.menuItemId}:${figure(option)}`);
    }
  }
  for (const assignment of draft.assignments) {
    for (const over of assignment.overrides) {
      const pricing = over.mode === null ? null : { mode: over.mode, amount: over.amount, bps: over.bps };
      if (pricing !== null && takesMoneyOff(pricing)) {
        figures.add(`override:${assignment.menuItemId}:${over.menuItemId}:${figure(pricing)}`);
      }
    }
  }
  return figures;
}

/**
 * Whether saving `draft` over `stored` (`null` for a new group) adds or changes a price that takes
 * money off. One stored and kept as it is does not; the cloud's answer is final.
 */
export function setsNegativePrice(draft: GroupDraft, stored: GroupDraft | null): boolean {
  const kept = stored === null ? new Set<string>() : negativeFigures(stored);
  return [...negativeFigures(draft)].some((figure) => !kept.has(figure));
}

/** Whether `stored` (`null` for a new group) takes money off on this option, or on this item's override of it. */
export function storedNegative(
  stored: GroupDraft | null,
  optionId: string,
  assignmentId: string | null = null,
): boolean {
  if (stored === null) {
    return false;
  }
  if (assignmentId === null) {
    const option = stored.options.find((row) => row.menuItemId === optionId);
    return option !== undefined && takesMoneyOff(option);
  }
  const over = stored.assignments
    .find((row) => row.menuItemId === assignmentId)
    ?.overrides.find((row) => row.menuItemId === optionId);
  return (
    over !== undefined && over.mode !== null && takesMoneyOff({ mode: over.mode, amount: over.amount, bps: over.bps })
  );
}
