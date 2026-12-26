// The choices for an item with option groups (ADR-0127, ADR-0291): each group the item asks, its
// rule for this item, and its options with what each adds. The order screen draws this inside its
// picker, with Add and Cancel under it.
//
// - An option may be taken more than once (up to its limit): a tap adds one, "−" takes one off,
//   and the count shows on the option. A full single-choice group swaps, as it always has.
// - An option that is an item with groups of its own opens them under it, indented ("Coke → no
//   ice"): the nested sheet. Taking the option off takes its choices with it.
// - A half-and-half group names each choice as a half ("½"), and says how the halves are charged:
//   at the dearer half or at their average.
// - A group of preset notes ("No onion") says the notes go to the kitchen only.
// - A combo (ADR-0295) says so above its slots, each slot a group under its own name. The price the
//   sheet shows is the combo's own; how it splits over the dishes is the edge's to work out.
//
// The arithmetic is `../state/options.ts`; nothing here decides what is allowed.

import { For, Show } from "solid-js";

import type { MenuItemResponse } from "../api/schemas";
import { t } from "../i18n";
import { isCombo } from "../state/combo";
import { formatAmount } from "../state/store";
import {
  type Asked,
  askedGroups,
  type Choice,
  depthOf,
  type Gap,
  lessOf,
  MAX_OPTION_DEPTH,
  type MenuView,
  type Offered,
  tapOption,
} from "../state/options";

/** What a group says above its options: its rule, and how its choices are charged. */
function groupHint(asked: Asked): string {
  const rule =
    asked.min >= 1
      ? t("order.choose_required_n", { group: asked.group.display_name, min: asked.min, max: asked.max })
      : t("order.choose_optional_n", { group: asked.group.display_name, max: asked.max });
  const charged =
    asked.group.pricing_mode === "GROUP_PRICING_MODE_MAX"
      ? t("order.choose_priced_max")
      : asked.group.pricing_mode === "GROUP_PRICING_MODE_AVERAGE_ROUND_UP"
        ? t("order.choose_priced_average")
        : "";
  const notes = asked.group.kitchen_only ? t("order.choose_kitchen_only") : "";
  return [rule, charged, notes].filter((part) => part !== "").join(" · ");
}

/** One option: a tap adds one, "−" takes one off, and the count shows on it. */
function OptionButton(props: {
  asked: Asked;
  option: Offered;
  member: MenuItemResponse | undefined;
  at: number;
  choices: readonly Choice[];
  chooseModifier: (asked: Asked, option: Offered) => void;
  onChoices: (choices: Choice[]) => void;
}) {
  return (
    <Show when={props.member}>
      {(member) => {
        const at = () => props.at;
        const quantity = () => props.choices[at()]?.quantity ?? 0;
        return (
          <div class="flex items-stretch gap-1">
            <button
              type="button"
              class="flex min-h-touch flex-1 items-center justify-between gap-2 rounded-token border border-line px-3 text-start disabled:opacity-50"
              classList={{
                "bg-primary text-primary-ink": quantity() > 0,
                "bg-surface text-ink": quantity() === 0,
              }}
              // A choice the kitchen has run out of, or the console withdrew, cannot be
              // made; one already chosen stays tappable, so it can still be taken off.
              disabled={!member().available && quantity() === 0}
              aria-pressed={quantity() > 0}
              data-step="chooseModifier"
              onClick={() => props.chooseModifier(props.asked, props.option)}
            >
              <span classList={{ "line-through": member().sold_out === true }}>
                {props.asked.group.split ? t("order.choose_half", { name: member().display_name }) : member().display_name}
                <Show when={quantity() > 1}>
                  <span class="ms-1 tabular-nums" data-outcome="option-quantity">
                    {t("order.choose_times", { count: quantity() })}
                  </span>
                </Show>
              </span>
              <Show
                when={member().available}
                fallback={
                  <span class="text-sm text-ink-muted">
                    {member().sold_out === true ? t("order.sold_out") : t("order.unavailable")}
                  </span>
                }
              >
                {/* A free choice says nothing rather than saying zero. */}
                <Show when={(props.option.price?.amount_minor ?? 0) !== 0 && props.option.price}>
                  {(price) => (
                    <span class="tabular-nums text-ink-muted">
                      {price().amount_minor > 0 ? "+ " : "− "}
                      {formatAmount({ ...price(), amount_minor: Math.abs(price().amount_minor) })}
                    </span>
                  )}
                </Show>
              </Show>
            </button>
            <Show when={quantity() > 0 && props.option.maxQuantity > 1}>
              <button
                type="button"
                class="min-h-touch rounded-token border border-line px-2"
                aria-label={t("order.choose_less", { name: member().display_name })}
                onClick={() => props.onChoices(lessOf(props.choices, at()))}
              >
                −
              </button>
            </Show>
          </div>
        );
      }}
    </Show>
  );
}

/** The groups under `parent` (the item, or a chosen option), each with its options. */
function Groups(props: {
  item: MenuItemResponse;
  parent: number | null;
  choices: readonly Choice[];
  onChoices: (choices: Choice[]) => void;
  menu: MenuView;
  gap: Gap | undefined;
}) {
  const chooseModifier = (asked: Asked, option: Offered) =>
    props.onChoices(tapOption(props.choices, props.parent, asked, option, props.menu));
  const indexOf = (asked: Asked, option: Offered) =>
    props.choices.findIndex(
      (choice) =>
        choice.parent === props.parent &&
        choice.groupId === asked.group.modifier_group_id &&
        choice.menuItemId === option.menuItemId,
    );
  // The group a press of Add found short: focusable, so Add can move focus to it, and saying there
  // what it still needs (ADR-0321 decision 2).
  const shortHere = (asked: Asked) =>
    props.gap !== undefined && props.gap.parent === props.parent && props.gap.groupId === asked.group.modifier_group_id ? props.gap : undefined;
  return (
    <For each={askedGroups(props.item, props.menu)}>
      {(asked) => (
        <div
          class="mt-3 rounded-token"
          classList={{ "outline outline-2 outline-danger outline-offset-4": shortHere(asked) !== undefined }}
          data-option-group={asked.group.modifier_group_id}
          data-choice-gap={shortHere(asked) === undefined ? undefined : ""}
          tabindex={shortHere(asked) === undefined ? undefined : -1}
        >
          <p class="text-sm text-ink-muted">{groupHint(asked)}</p>
          <Show when={shortHere(asked)}>
            {(gap) => (
              <p class="mt-1 text-sm font-semibold text-danger" role="alert" data-outcome="choice-gap">
                {t("order.choose_missing", { group: gap().name, count: gap().short })}
              </p>
            )}
          </Show>
          <div class="mt-2 grid grid-cols-2 gap-2">
            <For each={asked.options}>
              {(option) => (
                <OptionButton
                  asked={asked}
                  option={option}
                  member={props.menu.items.get(option.menuItemId)}
                  at={indexOf(asked, option)}
                  choices={props.choices}
                  chooseModifier={chooseModifier}
                  onChoices={props.onChoices}
                />
              )}
            </For>
          </div>
          {/* The nested sheet: each chosen option that asks groups of its own, indented under it. */}
          <For each={props.choices.map((choice, at) => ({ choice, at }))}>
            {(entry) => (
              <Show
                when={
                  entry.choice.parent === props.parent &&
                  entry.choice.groupId === asked.group.modifier_group_id &&
                  depthOf(props.choices, entry.at) < MAX_OPTION_DEPTH &&
                  props.menu.items.get(entry.choice.menuItemId)
                }
              >
                {(child) => (
                  <Show when={askedGroups(child(), props.menu).length > 0}>
                    <div class="ms-4 mt-2 border-s-2 border-line ps-3" data-nested-under={child().menu_item_id}>
                      <p class="text-sm font-medium">{t("order.choose_for", { name: child().display_name })}</p>
                      <Groups
                        item={child()}
                        parent={entry.at}
                        choices={props.choices}
                        onChoices={props.onChoices}
                        menu={props.menu}
                        gap={props.gap}
                      />
                    </div>
                  </Show>
                )}
              </Show>
            )}
          </For>
        </div>
      )}
    </For>
  );
}

/** Every group the item asks, with the ones its chosen options ask nested under them. */
export function OptionSheet(props: {
  item: MenuItemResponse;
  choices: readonly Choice[];
  onChoices: (choices: Choice[]) => void;
  menu: MenuView;
  /** The group a press of Add found short, if any. */
  gap?: Gap | undefined;
}) {
  return (
    <>
      <Show when={isCombo(props.item)}>
        <p class="text-sm font-medium" data-outcome="combo-sheet">
          {t("order.combo_sheet")}
        </p>
      </Show>
      <Groups item={props.item} parent={null} choices={props.choices} onChoices={props.onChoices} menu={props.menu} gap={props.gap} />
    </>
  );
}
