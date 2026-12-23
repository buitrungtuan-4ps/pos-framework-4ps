// The cloud's quote of a line (#1646, ADR-0292 decision 4): the menu as authored now, priced by the
// store's own function, advisory. Typed from the generated OpenAPI schema (ADR-0177).

import { ApiError, requestJson } from "./client";
import type { components } from "./generated/admin";
import { t, type MessageKey } from "../i18n";

/** The quote request: the menu, the store whose tax table applies, the channel and the line. */
export type QuoteLineRequest = components["schemas"]["QuoteLineRequest"];
/** The priced line. */
export type LineQuoteView = components["schemas"]["LineQuoteView"];

/** `POST /admin/catalog/quote`. */
export const quoteLine = (body: QuoteLineRequest) =>
  requestJson<LineQuoteView>("POST", "/admin/catalog/quote", body);

/** Why the store would refuse the line, by the reason the cloud names in its `422`. */
const REFUSAL: Readonly<Record<string, MessageKey>> = {
  NOT_PUBLISHED: "quote.refused.NOT_PUBLISHED",
  NOT_ON_MENU: "quote.refused.NOT_ON_MENU",
  NOT_AVAILABLE: "quote.refused.NOT_AVAILABLE",
  NOT_SOLD_ALONE: "quote.refused.NOT_SOLD_ALONE",
  TAX_RATE_NOT_CONFIGURED: "quote.refused.TAX_RATE_NOT_CONFIGURED",
  OPEN_PRICE: "quote.refused.OPEN_PRICE",
  INVALID_CHOICES: "quote.refused.INVALID_CHOICES",
};

/**
 * A quote refusal in the operator's words, or `null` for any other failure, which shows the
 * server's own message. A reason a newer cloud names and this console does not know is shown as the
 * server's message too, never as a blank.
 */
export function quoteRefusal(caught: unknown): string | null {
  if (!(caught instanceof ApiError) || caught.status !== 422) {
    return null;
  }
  const key = caught.details.map((detail) => REFUSAL[detail.reason]).find((found) => found !== undefined);
  return key === undefined ? null : t(key);
}
