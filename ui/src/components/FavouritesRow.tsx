// The order screen's favourites row (ADR-0312 decision 3): the buttons of the category the store
// names in `menu_screen.favourites_category_id`, above the tabs on every tab, in the layout's order
// and the package's columns. Not drawn where the store names none, where it sells nothing, or where
// the package's `menu_buttons` node switches it off on this device class.

import { For, Show, type JSX } from "solid-js";

import type { LayoutButton, LayoutCategory } from "../api/schemas";
import { t } from "../i18n";
import { MenuGrid } from "./MenuGrid";

export function FavouritesRow(props: {
  category: LayoutCategory | undefined;
  shown: boolean;
  button: (button: LayoutButton) => JSX.Element;
}): JSX.Element {
  return (
    <Show when={props.shown ? props.category : undefined}>
      {(category) => (
        <section class="mb-3" aria-label={t("order.favourites")} data-outcome="favourites">
          <h3 class="mb-2 text-xs font-semibold uppercase tracking-wide text-ink-muted">{t("order.favourites")}</h3>
          <MenuGrid>
            <For each={category().buttons}>{(button) => props.button(button)}</For>
          </MenuGrid>
        </section>
      )}
    </Show>
  );
}
