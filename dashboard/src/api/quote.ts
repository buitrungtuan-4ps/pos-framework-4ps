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
  NOT_OFFERED: "quote.refused.NOT_OFFERED",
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

/** A `POST /admin/catalog/quote/drafts` body: unsaved group or rule, and the items to price. */
export type QuoteDraftsRequest = components["schemas"]["QuoteDraftsRequest"];
/** Each item priced, in request order. */
export type DraftsQuoteView = components["schemas"]["DraftsQuoteView"];
/** One item's prices under the draft. */
export type ItemPreviewView = components["schemas"]["ItemPreviewView"];
/** One option of the draft group on one item. */
export type OptionPreviewView = components["schemas"]["OptionPreviewView"];

/** The most items one drafts quote prices. */
export const MOST_DRAFT_ITEMS = 200;

/**
 * `POST /admin/catalog/quote/drafts` (#1650): the menu priced through `pos-core` as it would be
 * with the draft group or price rule saved. Nothing is written.
 */
export const quoteDrafts = (body: QuoteDraftsRequest) =>
  requestJson<DraftsQuoteView>("POST", "/admin/catalog/quote/drafts", body);

/** Why a previewed line would be refused, in the operator's words; `null` when it would not be. */
export function refusalReasonWords(reason: string | undefined): string | null {
  if (reason === undefined) {
    return null;
  }
  const key = REFUSAL[reason];
  return key === undefined ? reason : t(key);
}
