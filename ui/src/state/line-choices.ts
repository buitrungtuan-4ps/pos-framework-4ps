// What a line's options read as, wherever the line is shown: the order screen and the kitchen board
// ([ADR-0291](../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)).
//
// A line that carries its options as a tree (`modifier_choices`) reads as rows, each indented under
// the choice it was made for ("Lemonade" › "No ice"), a half named "½ Margherita", more than one of
// an option "Extra cheese ×2". A row from a group of preset notes is marked kitchen-only, which the
// guest's documents leave out. A line from an edge or a device older than the tree reads as before:
// one row per chosen id.
//
// Names come from the live price book, as `modifierNames` has them, falling back to the name the
// edge captured and then to the id, so a cook never sees a blank.

import type { ModifierGroup } from "../api/schemas";
import { t } from "../i18n";

/** One chosen option on a line, as the till holds it. */
export interface LineChoice {
  readonly menuItemId: string;
  readonly groupId?: string;
  readonly quantity: number;
  /** The index of the choice it was made for, `null` for the line's own item. */
  readonly parent: number | null;
  /** The name the edge captured when the line was added. */
  readonly name: string;
}

/** One row to draw. */
export interface ChoiceRow {
  readonly key: string;
  readonly text: string;
  /** 1 for an option of the item, 2 for an option of an option. */
  readonly depth: number;
  readonly kitchenOnly: boolean;
}

/** A line's `modifier_choices` from an event payload or a read, checked element by element. */
export function parseChoices(raw: unknown): LineChoice[] | undefined {
  if (!Array.isArray(raw) || raw.length === 0) {
    return undefined;
  }
  const choices: LineChoice[] = [];
  for (const entry of raw) {
    if (entry === null || typeof entry !== "object") {
      return undefined;
    }
    const fields = entry as Record<string, unknown>;
    const id = fields["menu_item_id"];
    if (typeof id !== "string") {
      return undefined;
    }
    const quantity = fields["quantity"];
    const parent = fields["parent_index"];
    const group = fields["modifier_group_id"];
    const name = fields["display_name"];
    choices.push({
      menuItemId: id,
      groupId: typeof group === "string" ? group : undefined,
      quantity: typeof quantity === "number" && quantity > 0 ? quantity : 1,
      parent: typeof parent === "number" && parent >= 0 && parent < choices.length ? parent : null,
      name: typeof name === "string" ? name : id,
    });
  }
  return choices;
}

/**
 * The rows a line's options read as. `nameOf` is the live price book's name for an id; `groups` are
 * the published groups, which say whether a choice is a half or a kitchen note.
 */
export function choiceRows(
  choices: readonly LineChoice[] | undefined,
  flatIds: readonly string[],
  nameOf: (id: string) => string | undefined,
  groups: readonly ModifierGroup[],
): ChoiceRow[] {
  if (choices === undefined || choices.length === 0) {
    return flatIds.map((id, at) => ({ key: `${at}`, text: nameOf(id) ?? id, depth: 1, kitchenOnly: false }));
  }
  const depthOf = (at: number): number => {
    let depth = 1;
    let parent = choices[at]?.parent ?? null;
    while (parent !== null && depth < choices.length) {
      depth += 1;
      parent = choices[parent]?.parent ?? null;
    }
    return depth;
  };
  return choices.map((choice, at) => {
    const group = groups.find((candidate) => candidate.modifier_group_id === choice.groupId);
    const name = nameOf(choice.menuItemId) ?? choice.name;
    const half = group?.split === true ? t("order.choose_half", { name }) : name;
    return {
      key: `${at}`,
      text: choice.quantity > 1 ? `${half} ${t("order.choose_times", { count: choice.quantity })}` : half,
      depth: depthOf(at),
      kitchenOnly: group?.kitchen_only === true,
    };
  });
}
