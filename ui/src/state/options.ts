// What the till asks about an item with option groups
// ([ADR-0291](../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)),
// and the choices made, as a tree.
//
// - **What is asked.** Each group the item names, with the item's own minimum and maximum where its
//   `modifier_assignments` set them, and each option with the price the edge published for this
//   channel (an item's own override first), whether it starts chosen and how many one line may take.
//   A group authored before options offers its members at their own prices, as before.
// - **Nesting.** An option is an item, and its own groups are asked under it ("Coke → no ice"), to
//   `MAX_OPTION_DEPTH` items deep. A choice records the index of the choice it is under, which is
//   the `parent_index` a line's `modifier_choices` carries.
// - **The price shown.** A group's choices add up by its pricing mode: `SUM`, `MAX` (half-and-half
//   at the dearer half) or `AVERAGE_ROUND_UP`, each choice listed once per unit of quantity, and a
//   nested choice adds to the option it is under. It is the figure the till shows; the edge prices
//   the line with `pos-core` and its figure is the one recorded.
//
// Pure: no reads, no signals. Nothing here is personal data.

import type { MenuItemResponse, ModifierGroup } from "../api/schemas";
import type { Money } from "../lib/money";

/** The deepest chain of items an option may nest to: item → option → option's option. */
export const MAX_OPTION_DEPTH = 3;

/** One option as the sheet offers it. */
export interface Offered {
  readonly menuItemId: string;
  /** What one of it adds before the group's pricing mode; `null` when the till cannot price it. */
  readonly price: Money | null;
  readonly preselected: boolean;
  readonly maxQuantity: number;
}

/** One group as it is asked on one item. */
export interface Asked {
  readonly group: ModifierGroup;
  readonly min: number;
  readonly max: number;
  readonly options: readonly Offered[];
}

/** One choice: which option, how many, in which group, under which earlier choice (or the item). */
export interface Choice {
  readonly menuItemId: string;
  readonly groupId: string;
  readonly quantity: number;
  /** The index of the choice it is under in the same list, `null` for the line's own item. */
  readonly parent: number | null;
}

/** The menu as these functions read it. */
export interface MenuView {
  readonly items: ReadonlyMap<string, MenuItemResponse>;
  readonly groups: readonly ModifierGroup[];
}

/** The groups `item` asks, in the order it names them, each with the item's own rule. */
export function askedGroups(item: MenuItemResponse, menu: MenuView): Asked[] {
  return item.modifier_group_ids.flatMap((groupId) => {
    const group = menu.groups.find((candidate) => candidate.modifier_group_id === groupId);
    if (group === undefined) {
      return [];
    }
    const own = (item.modifier_assignments ?? []).find((rule) => rule.modifier_group_id === groupId);
    const overrides = new Map((own?.option_overrides ?? []).map((option) => [option.menu_item_id, option]));
    const linked = group.options ?? [];
    const options: Offered[] =
      linked.length > 0
        ? linked.map((option) => {
            const over = overrides.get(option.menu_item_id);
            return {
              menuItemId: option.menu_item_id,
              price: (over ?? option).price,
              preselected: (over ?? option).preselected ?? false,
              maxQuantity: option.max_quantity ?? 1,
            };
          })
        : group.member_menu_item_ids.map((id) => ({
            menuItemId: id,
            price: menu.items.get(id)?.unit_price ?? null,
            preselected: false,
            maxQuantity: 1,
          }));
    return [{ group, min: own?.min_select ?? group.min_select, max: own?.max_select ?? group.max_select, options }];
  });
}

/** The choices an item starts with: every preselected option, and the ones preselected under it. */
export function preselected(item: MenuItemResponse, menu: MenuView, itemDepth = 1): Choice[] {
  const choices: Choice[] = [];
  const walk = (under: MenuItemResponse, parent: number | null, depth: number) => {
    if (depth >= MAX_OPTION_DEPTH) {
      return;
    }
    for (const asked of askedGroups(under, menu)) {
      for (const option of asked.options.filter((offered) => offered.preselected).slice(0, asked.max)) {
        const at = choices.push({ menuItemId: option.menuItemId, groupId: asked.group.modifier_group_id, quantity: 1, parent }) - 1;
        const child = menu.items.get(option.menuItemId);
        if (child !== undefined) {
          walk(child, at, depth + 1);
        }
      }
    }
  };
  walk(item, null, itemDepth);
  return choices;
}

/** How many are chosen in `groupId` under `parent`: the sum of their quantities. */
export function countIn(choices: readonly Choice[], parent: number | null, groupId: string): number {
  return choices
    .filter((choice) => choice.parent === parent && choice.groupId === groupId)
    .reduce((sum, choice) => sum + choice.quantity, 0);
}

/** `choices` without the one at `index` and everything under it, the parents renumbered. */
export function withoutChoice(choices: readonly Choice[], index: number): Choice[] {
  return removing(choices, index).kept;
}

/** `withoutChoice`, with where each surviving index went. */
function removing(choices: readonly Choice[], index: number): { kept: Choice[]; renumber: Map<number, number> } {
  const gone = new Set<number>([index]);
  choices.forEach((choice, at) => {
    if (choice.parent !== null && gone.has(choice.parent)) {
      gone.add(at);
    }
  });
  const renumber = new Map<number, number>();
  const kept: Choice[] = [];
  choices.forEach((choice, at) => {
    if (!gone.has(at)) {
      renumber.set(at, kept.length);
      kept.push(choice);
    }
  });
  return {
    kept: kept.map((choice) => ({ ...choice, parent: choice.parent === null ? null : (renumber.get(choice.parent) ?? null) })),
    renumber,
  };
}

/**
 * One tap on an option: chosen once more, up to its quantity limit and the group's maximum. A group
 * already full (a single-choice "Size") swaps the earliest choice for this one, as the picker always
 * has. A tap on an option at its limit takes it off.
 */
export function tapOption(
  choices: readonly Choice[],
  parent: number | null,
  asked: Asked,
  option: Offered,
  menu: MenuView,
): Choice[] {
  const groupId = asked.group.modifier_group_id;
  const index = choices.findIndex(
    (choice) => choice.parent === parent && choice.groupId === groupId && choice.menuItemId === option.menuItemId,
  );
  const full = countIn(choices, parent, groupId) >= asked.max;
  const current = index >= 0 ? choices[index] : undefined;
  if (current !== undefined && (current.quantity >= option.maxQuantity || full)) {
    return withoutChoice(choices, index);
  }
  if (current !== undefined) {
    return choices.map((choice, at) => (at === index ? { ...choice, quantity: choice.quantity + 1 } : choice));
  }
  let next = [...choices];
  let parentAfter = parent;
  if (full) {
    const earliest = next.findIndex((choice) => choice.parent === parent && choice.groupId === groupId);
    if (earliest < 0) {
      return next;
    }
    const removed = removing(next, earliest);
    next = removed.kept;
    parentAfter = parent === null ? null : (removed.renumber.get(parent) ?? null);
  }
  const at = next.push({ menuItemId: option.menuItemId, groupId, quantity: 1, parent: parentAfter }) - 1;
  // An option with groups of its own starts with what they preselect.
  const child = menu.items.get(option.menuItemId);
  if (child !== undefined) {
    for (const nested of preselected(child, menu, depthOf(next, at))) {
      next.push({ ...nested, parent: nested.parent === null ? at : at + 1 + nested.parent });
    }
  }
  return next;
}

/** One fewer of the option at `index`, or off when it was the last. */
export function lessOf(choices: readonly Choice[], index: number): Choice[] {
  const current = choices[index];
  if (current === undefined) {
    return [...choices];
  }
  return current.quantity > 1
    ? choices.map((choice, at) => (at === index ? { ...choice, quantity: choice.quantity - 1 } : choice))
    : withoutChoice(choices, index);
}

/** How many items deep the choice at `index` sits: 2 for an option of the line's item. */
export function depthOf(choices: readonly Choice[], index: number): number {
  let depth = 1;
  let at: number | null = index;
  while (at !== null && depth <= MAX_OPTION_DEPTH + 1) {
    depth += 1;
    at = choices[at]?.parent ?? null;
  }
  return depth;
}

/** A group not yet satisfied: which, under which chosen option (`null`: the item), and by how much. */
export interface Gap {
  readonly groupId: string;
  readonly parent: number | null;
  readonly name: string;
  /** How many more it needs; 0 for a group holding more than it allows. */
  readonly short: number;
}

/**
 * The first group, in the order the sheet draws them (each group, then what its chosen options ask
 * under it), that is not satisfied; `undefined` when every one is.
 */
export function firstGap(item: MenuItemResponse, choices: readonly Choice[], menu: MenuView): Gap | undefined {
  const find = (under: MenuItemResponse, parent: number | null): Gap | undefined => {
    for (const asked of askedGroups(under, menu)) {
      const groupId = asked.group.modifier_group_id;
      const count = countIn(choices, parent, groupId);
      if (count < asked.min || count > asked.max) {
        return { groupId, parent, name: asked.group.display_name, short: Math.max(asked.min - count, 0) };
      }
      for (const [at, choice] of choices.entries()) {
        const child = choice.parent === parent && choice.groupId === groupId ? menu.items.get(choice.menuItemId) : undefined;
        const gap = child === undefined || depthOf(choices, at) >= MAX_OPTION_DEPTH ? undefined : find(child, at);
        if (gap !== undefined) {
          return gap;
        }
      }
    }
    return undefined;
  };
  return find(item, null);
}

/** Whether every group is satisfied, on the item and under every chosen option that asks its own. */
export function choicesSatisfied(item: MenuItemResponse, choices: readonly Choice[], menu: MenuView): boolean {
  return firstGap(item, choices, menu) === undefined;
}

/** What the options under `parent` add, by each group's pricing mode, in minor units. */
export function optionsCharge(item: MenuItemResponse, choices: readonly Choice[], parent: number | null, menu: MenuView): number {
  return askedGroups(item, menu).reduce((total, asked) => {
    const listed: number[] = [];
    choices.forEach((choice, at) => {
      if (choice.parent !== parent || choice.groupId !== asked.group.modifier_group_id) {
        return;
      }
      const offered = asked.options.find((option) => option.menuItemId === choice.menuItemId);
      const child = menu.items.get(choice.menuItemId);
      const nested = child === undefined ? 0 : optionsCharge(child, choices, at, menu);
      for (let unit = 0; unit < choice.quantity; unit += 1) {
        listed.push((offered?.price?.amount_minor ?? 0) + nested);
      }
    });
    return total + groupCharge(asked.group.pricing_mode, listed);
  }, 0);
}

/** One group's charge over its listed prices, by its pricing mode, as `pos-core` reckons it. */
export function groupCharge(mode: string | undefined, listed: readonly number[]): number {
  if (listed.length === 0) {
    return 0;
  }
  const sum = listed.reduce((total, price) => total + price, 0);
  switch (mode) {
    case "GROUP_PRICING_MODE_MAX":
      return Math.max(...listed);
    case "GROUP_PRICING_MODE_AVERAGE_ROUND_UP":
      return Math.ceil(sum / listed.length);
    default:
      return sum;
  }
}

/** The line's unit price as the till shows it: the item's, plus what its options add. */
export function unitPriceWith(item: MenuItemResponse, choices: readonly Choice[], menu: MenuView): Money {
  return {
    currency_code: item.unit_price.currency_code,
    amount_minor: item.unit_price.amount_minor + optionsCharge(item, choices, null, menu),
  };
}

/** Each choice's item once per unit of quantity, in order: a line's `modifier_menu_item_ids`. */
export function flatModifiers(choices: readonly Choice[]): string[] {
  return choices.flatMap((choice) => Array.from({ length: choice.quantity }, () => choice.menuItemId));
}

/** The choices as a line's `modifier_choices`: each item, its quantity, and the choice it is under. */
export function wireChoices(
  choices: readonly Choice[],
): { menu_item_id: string; quantity: number; parent_index?: number }[] {
  return choices.map((choice) => ({
    menu_item_id: choice.menuItemId,
    quantity: choice.quantity,
    ...(choice.parent === null ? {} : { parent_index: choice.parent }),
  }));
}
