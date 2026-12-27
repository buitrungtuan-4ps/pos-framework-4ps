// The row of category tabs over the order screen's menu (F15, `../screens/Order.tsx`). A large
// store's menu drew every category at once, 23,000 px tall, so the grid shows one category at a
// time, picked here. The row stays pinned at the top of the menu as it scrolls. It is one line that
// scrolls sideways; the edge with categories past it fades, and the chosen one is kept in view
// (`../lib/more-cue.ts`).

import { For } from "solid-js";

import type { LayoutCategory } from "../api/schemas";
import { t } from "../i18n";
import { moreCue } from "../lib/more-cue";

export function CategoryTabs(props: {
  readonly categories: readonly LayoutCategory[];
  /** Whether the grid shows this category now. */
  readonly isShown: (category: LayoutCategory) => boolean;
  readonly pick: (categoryId: string) => void;
}) {
  return (
    // The fade is a mask on the scroller inside the pinned row, so the row's ground stays opaque
    // and the menu scrolling under it never shows through the faded edge.
    <div class="sticky top-0 z-[1] -mx-1 mb-3 bg-canvas">
      <div ref={moreCue} class="overflow-x-auto px-1 py-1" role="tablist" aria-label={t("order.categories")}>
        <div class="flex w-max gap-2">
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
      </div>
    </div>
  );
}
