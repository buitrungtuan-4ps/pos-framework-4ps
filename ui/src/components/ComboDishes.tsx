// What was chosen on a line of the order screen, and a combo line's dishes (ADR-0295,
// `../state/combo`): each dish with what was chosen under it, its share of the combo's price where
// the edge sent one, and "Void this dish" where the store's setting allows it. A share the edge did
// not send is not shown, never worked out here.

import { For, Show } from "solid-js";

import type { MenuItemResponse } from "../api/schemas";
import { t } from "../i18n";
import { type ComboDish, comboDishes, isCombo, voidsOneDish } from "../state/combo";
import type { ChoiceRow } from "../state/line-choices";
import { formatAmount, type OrderLine } from "../state/store";
import { ChoiceList } from "./ChoiceList";

/** The dishes, under the combo. `askVoidDish` is absent where no dish may be voided on this line. */
export function ComboDishes(props: {
  dishes: readonly ComboDish[];
  struck: boolean;
  voiding?: number;
  disabled?: boolean;
  askVoidDish?: (dish: ComboDish) => void;
}) {
  return (
    <span class="block" data-outcome="combo-dishes">
      <For each={props.dishes}>
        {(dish) => (
          <span class="flex items-start gap-2" data-combo-dish={dish.index}>
            <span class="min-w-0 flex-1">
              <ChoiceList rows={dish.rows} struck={props.struck || props.voiding === dish.index} />
            </span>
            <Show when={dish.share}>
              {(share) => (
                <span class="text-sm tabular-nums text-ink-muted" data-outcome="combo-dish-share">
                  {formatAmount(share().allocated)}
                </span>
              )}
            </Show>
            <Show
              when={props.voiding !== dish.index}
              fallback={
                <span class="text-sm text-ink-muted" data-outcome="combo-dish-voiding">
                  {t("order.combo_dish_voiding")}
                </span>
              }
            >
              <Show when={props.askVoidDish}>
                {(askVoidDish) => (
                  <button
                    type="button"
                    class="min-h-touch rounded-token border border-line px-2 text-sm text-ink-muted disabled:opacity-50"
                    disabled={props.disabled === true || props.voiding !== undefined}
                    data-step="askVoidDish"
                    onClick={() => askVoidDish()(dish)}
                  >
                    {t("order.combo_dish_void")}
                  </button>
                )}
              </Show>
            </Show>
          </span>
        )}
      </For>
    </span>
  );
}

/**
 * What was chosen on a line, under its name: a combo's dishes (`ComboDishes`), or any other line's
 * choices as rows. "Void this dish" is offered where `mayVoid` (the person may void the line and it
 * is on the edge), the store's resolved rule reprices without the dish, and every dish has its share.
 */
export function LineChoices(props: {
  line: OrderLine;
  item: MenuItemResponse | undefined;
  rows: readonly ChoiceRow[];
  struck: boolean;
  mayVoid: boolean;
  reasonsReady: boolean;
  onVoid: (dish: ComboDish) => void;
}) {
  const dishes = () =>
    props.line.componentShares !== undefined || isCombo(props.item)
      ? comboDishes(props.line.modifierChoices, props.rows, props.line.componentShares)
      : [];
  const voidable = () =>
    props.mayVoid && voidsOneDish(props.item) && dishes().length > 0 && dishes().every((dish) => dish.share !== undefined);
  return (
    <Show
      when={dishes().length > 0}
      fallback={<ChoiceList rows={props.rows} struck={props.struck} />}
    >
      <ComboDishes
        dishes={dishes()}
        struck={props.struck}
        voiding={props.line.voidingDish}
        disabled={!props.reasonsReady}
        askVoidDish={voidable() ? props.onVoid : undefined}
      />
    </Show>
  );
}
