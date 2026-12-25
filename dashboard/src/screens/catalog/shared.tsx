// Small helpers shared by the catalog sub-screens (ADR-0082, Track F3). The 1,898-line monolith is
// split into kit-based sub-screens under `screens/catalog/`; the few things they all need — the
// channel-label map, the per-locale/price-sheet helpers, an error-to-message coercion, and the
// active/archived status pill — live here so no sub-screen re-declares them. All user-visible text is
// still fed through `t()` (ADR-0020); this file carries none of its own beyond the status labels.

import type { JSX } from "solid-js";

import { ApiError } from "../../api/client";
import type { EntityStatus } from "../../api/schemas";
import { t } from "../../i18n";
import type { MessageKey } from "../../i18n";
import { StatusBadge } from "../../components/ui";
import { apiMessage, isStale } from "../../lib/errors";
import { SALES_CHANNELS } from "../../lib/channels";


/** A blank per-channel price sheet: every known channel maps to `null` (not priced); a channel a
 *  newer cloud sent is added when a placement that prices it is loaded, so its price is kept. Amounts are integer
 *  minor units — what `amount_minor` stores, and what `MoneyField` emits from a figure the operator
 *  typed as money ([ADR-0135](../../../../docs/adr/0135-the-console-reads-money-the-way-the-till-does.md)). */
export const emptyPriceSheet = (): Record<string, number | null> =>
  Object.fromEntries(SALES_CHANNELS.map((channel) => [channel, null]));

// Drops blank-key or blank-value entries from an edited per-locale name map and trims both sides, so a
// row the operator left empty never ships as a `""` translation (ADR-0074). The server cleans too;
// this keeps the request tidy.
export const cleanTranslations = (raw: Record<string, string>): Record<string, string> => {
  const cleaned: Record<string, string> = {};
  for (const [locale, name] of Object.entries(raw)) {
    const key = locale.trim();
    const value = name.trim();
    if (key && value) {
      cleaned[key] = value;
    }
  }
  return cleaned;
};

/**
 * The message to surface for a caught API failure — the server's message, or a stringified fallback.
 *
 * A `412` is the one failure whose server message is not the most useful thing to show: it says the
 * record changed, but not what the reader should do about it (ADR-0094). The prose here says both,
 * and [`isStale`] is what tells the caller to reload so the reader can see what changed.
 */
export const errorMessage = (caught: unknown): string => {
  if (isStale(caught)) {
    return t("catalog.stale");
  }
  return apiMessage(caught);
};

/** Why a store cannot sell an item on a menu, by the token the cloud names it with. */
const UNSELLABLE: Readonly<Record<string, MessageKey>> = {
  CURRENCY_MISMATCH: "catalog.unsellable.currency",
  TAX_RATE_NOT_CONFIGURED: "catalog.unsellable.taxRate",
};

/**
 * A menu publish the store refused because it cannot sell some of the items, in the operator's
 * words and naming each item; `null` for any other failure. The cloud names each item in a detail,
 * `items.<menu_item_id>`, as a fee publish names each rule a store cannot apply.
 */
export const unsellableMessage = (
  caught: unknown,
  itemName: (id: string) => string,
): string | null => {
  if (!(caught instanceof ApiError) || caught.status !== 422) {
    return null;
  }
  const lines = caught.details.flatMap((detail) => {
    const key = UNSELLABLE[detail.reason];
    return detail.field.startsWith("items.") && key !== undefined
      ? [t("catalog.unsellable.line", { item: itemName(detail.field.slice(6)), reason: t(key) })]
      : [];
  });
  return lines.length === 0 ? null : t("catalog.unsellable", { items: lines.join("; ") });
};

// `isStale` is re-exported, not redefined. It was *first* defined here, which is precisely why the
// thirty-one screens outside `catalog/` wrote the ApiError ternary by hand instead — a helper inside
// `catalog/` is a helper only the catalog can see (`lib/errors.ts`). The definition moved there in
// #263; this line stays so the five catalog sub-screens keep importing their shared vocabulary from
// one module. What must not survive is a second *definition*, which can drift from the first.
export { isStale } from "../../lib/errors";

/** The already-translated active/archived label. */
export const statusLabel = (status: EntityStatus): string =>
  status === "archived" ? t("catalog.statusArchived") : t("catalog.statusActive");

/** The active/archived status pill every catalog list shows, rendered from the shared label. */
export function StatusCell(props: { status: EntityStatus }): JSX.Element {
  return (
    <StatusBadge
      label={statusLabel(props.status)}
      tone={props.status === "archived" ? "archived" : "active"}
    />
  );
}
