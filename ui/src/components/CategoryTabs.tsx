// The row of category tabs over the order screen's menu (F15, `../screens/Order.tsx`). A large
// store's menu drew every category at once, 23,000 px tall, so the grid shows one category at a
// time, picked here. The row stays pinned at the top of the menu as it scrolls.

import { For } from "solid-js";

import type { LayoutCategory } from "../api/schemas";
import { t } from "../i18n";

export function CategoryTabs(props: {
  readonly categories: readonly LayoutCategory[];
  /** Whether the grid shows this category now. */
  readonly isShown: (category: LayoutCategory) => boolean;
  readonly pick: (categoryId: string) => void;
}) {
  return (
    <div
      class="sticky top-0 z-[1] -mx-1 mb-3 flex gap-2 overflow-x-auto bg-canvas px-1 py-1"
      role="tablist"
      aria-label={t("order.categories")}
    >
      <For each={props.categories}>
        {(category) => (
          <button
            type="button"
            role="tab"
            aria-selected={props.isShown(category)}
            class="min-h-touch shrink-0 rounded-token border px-3 text-sm"
            classList={{
              "border-primary bg-selected text-selected-ink font-semibold": props.isShown(category),
              "border-line bg-surface text-ink": !props.isShown(category),
            }}
            onClick={() => props.pick(category.display_category_id)}
          >
            {category.name}
          </button>
        )}
      </For>
    </div>
  );
}
