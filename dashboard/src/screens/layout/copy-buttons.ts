// Copies one channel's sale-screen buttons to another, a request per button.
//
// It used to stop at the first refusal without reading the layout again, so the buttons it had
// already made were unknown to the page and trying again was refused for each of them. Every button
// is now tried, the caller reads again whatever happened, and a button that is already as it should
// be is left alone, so trying again does only what is left.

import { api } from "../../api/client";
import type { LayoutButton } from "../../api/schemas";
import { t } from "../../i18n";
import type { KnownSalesChannel } from "../../lib/channels";
import { apiMessage } from "../../lib/errors";

/** The most refusals a message names; the count says how many there are. */
const NAMED_MAX = 5;

/** What a write of `button` on another channel carries. */
const fieldsOf = (button: LayoutButton) => ({
  displayCategoryId: button.display_category_id,
  displaySubcategoryId: button.display_subcategory_id,
  label: button.label,
  gridColumn: button.position?.column ?? null,
  gridRow: button.position?.row ?? null,
  sort: button.sort,
});

/**
 * Copies `source` onto `target`, whose buttons are read from `all`. A button there is overwritten at
 * the version it was read at, so one somebody edited since refuses the write instead of losing their
 * change (ADR-0095). Answers what was refused, in words, or `""`.
 */
export async function copyButtons(
  tenant: string,
  source: readonly LayoutButton[],
  target: KnownSalesChannel,
  all: readonly LayoutButton[],
  itemName: (id: string) => string,
): Promise<string> {
  const there = new Map(all.filter((button) => button.sales_channel === target).map((button) => [button.menu_item_id, button]));
  const refused: string[] = [];
  for (const button of source) {
    const fields = fieldsOf(button);
    const already = there.get(button.menu_item_id);
    if (already && JSON.stringify(fieldsOf(already)) === JSON.stringify(fields)) {
      continue;
    }
    try {
      if (already) {
        await api.updateLayoutButton(tenant, target, button.menu_item_id, already.etag, fields);
      } else {
        await api.createLayoutButton(tenant, target, button.menu_item_id, fields);
      }
    } catch (caught) {
      refused.push(`${button.label || itemName(button.menu_item_id)}: ${apiMessage(caught)}`);
    }
  }
  return refused.length === 0
    ? ""
    : [t("layout.copyPartial", { copied: source.length - refused.length, refused: refused.length }), ...refused.slice(0, NAMED_MAX)].join("\n");
}
