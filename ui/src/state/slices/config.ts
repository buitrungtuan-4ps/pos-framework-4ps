// What the store publishes and the till obeys: the price book's store facts, the money format,
// the layout and the reason codes (`GET /api/menu`, `/api/locale`, `/api/layout`, `/api/reason-codes`).

import { reconcile } from "solid-js/store";
import { adoptStoreLanguage } from "../../i18n";
import {
  DEFAULT_SPLIT_WAYS_MAX,
  DEFAULT_TIP_PERCENTS,
  readSplitWaysMax,
  readTipPercents,
} from "../tender-keys";
import { applyPayFirst } from "../pay-first";
import { applyOrderChannels } from "../order-channels";
import type { MenuResponse, LocaleResponse } from "../../api/schemas";
import {
  FALLBACK_NUMBER_FORMAT,
  fallbackExponent,
  fallbackQuickCash,
  formatMoney,
  parseWhole,
  type Money,
  type MoneyStyle,
  type NumberFormat,
} from "../../lib/money";
import type { LayoutResponse } from "../../api/schemas";
import { indexCodes } from "../codes";
import { applyTabFlags } from "../tabs";
import { applyRecipientFlag } from "../recipient";
import { applyWeighing } from "../weigh";
import type { ReasonCodeEntry, ReasonCodesResponse } from "../../api/schemas";
import { setState, state } from "./core";
import { readWalkInChannel } from "./counter";

// A line on a walk-in: the guest's choice goes to the edge, which prices it itself (ADR-0146). The
// line drawn here carries the menu's price until the order screen next reads the check, which is the
// edge's figure; the counter shows the book of the channel its walk-ins open on (`walkInMenu`), the
// one the edge prices a walk-in from, so the two agree.

// The currency every amount on screen is in, as the edge reported it with the price book.
//
// Until roadmap **E5** five places wrote `"VND"` as a literal — the shift's opening float, the
// shift screen's expected/counted figures, one Pay label, the Pay screen's quick-cash notes and the
// takeaway counter's — so a store outside Vietnam would
// have shown and *sent* the wrong currency code on its own cash count. The edge has always known
// the answer (`MenuResponse.currency`, from the synced `locale` node); the app simply threw it
// away.
//
// `DEFAULT_CURRENCY` is the never-blank fallback for the window before the price book loads, in
// keeping with `DEFAULT_FLOOR` and `DEFAULT_STATION`: a till that shows no currency at all is worse
// than one showing the deployment's own, and the value is replaced wholesale by the edge's the
// moment `applyMenu` applies. A fork ships its own here.
const DEFAULT_CURRENCY = "VND";

export function storeCurrency(): string {
  return state.currency ?? DEFAULT_CURRENCY;
}

export function seatsEnabled(): boolean {
  return state.seatsEnabled;
}

/// Whether this store runs table service — the flag the home screen and the floor link read.
export function tablesEnabled(): boolean {
  return state.tablesEnabled;
}

/// Whether fired lines reach a kitchen board here.
export function kdsEnabled(): boolean {
  return state.kdsEnabled;
}

export function tipsEnabled(): boolean {
  return state.tipsEnabled;
}

// The tip keys the pay screen offers, as whole percentages of the bill in the store's order: what
// the edge sent, or the three it always offered where it sent nothing.
export function tipPercents(): readonly number[] {
  return state.tipPercents ?? DEFAULT_TIP_PERCENTS;
}

// The guest counts the pay screen's even split offers: every number from two up to the store's
// most, or up to six where the edge sent none. None where the store takes a bill in one payment
// (ADR-0220), since every share but the last is a payment of its own.
export function splitWays(): readonly number[] {
  if (!state.partPayments) {
    return [];
  }
  const most = state.splitWaysMax ?? DEFAULT_SPLIT_WAYS_MAX;
  return Array.from({ length: most - 1 }, (_, index) => index + 2);
}

// Whether the store accepts `method` (a `PAYMENT_METHOD_*` wire name).
//
// An unloaded or unrestricted store accepts everything, which is why both are `true` rather than
// only the unrestricted one: refusing every tender while the price book loads would leave a till
// with no way to take money at all, and the edge is the authority that refuses either way.
export function tenderAccepted(method: string): boolean {
  const accepted = state.acceptedTender;
  return accepted === null || accepted.includes(method);
}

// Applies the store's published price book (ADR-0063) to the projection, from the engine's read
// (`./registry`). An empty menu is a real answer — the store has published none — and the screen
// says so.
export function applyMenu(response: MenuResponse): void {
  // Merged by id rather than replaced, so an item that did not change keeps its place and its
  // button: an item brought back reads the price book again, and a till mid-tap in marking mode
  // must not have every button on the screen swapped under the next tap.
  setState("menu", reconcile(response.items, { key: "menu_item_id" }));
  indexCodes(response.items, response.scan_keystroke_window_ms, response.barcode_enabled);
  applyTabFlags(response);
  applyRecipientFlag(response);
  applyWeighing(response);
  setState("currency", response.currency);
  setState("tipsEnabled", response.tips_enabled);
  setState("seatsEnabled", response.seats_enabled);
  setState("modifierGroups", response.modifier_groups);
  setState("tablesEnabled", response.tables_enabled);
  setState("kdsEnabled", response.kds_enabled);
  setState("acceptedTender", response.accepted_tender);
  setState("tipPercents", readTipPercents(response.tip_percents));
  setState("splitWaysMax", readSplitWaysMax(response.split_ways_max));
  setState("walkInChannel", readWalkInChannel(response.walk_in_channel));
  applyOrderChannels(response);
  setState("checkBeforePayment", response.check_before_payment === true);
  setState("countryStanding", response.country_standing);
  setState("mayAskHqCorrection", response.may_ask_hq_correction === true);
  setState("discountEntry", response.discount_entry ?? "DISCOUNT_ENTRY_AMOUNT");
  setState("partPayments", response.part_payments === true);
  applyPayFirst(response);
  setState("coursesEnabled", response.courses_enabled);
  setState("courses", response.courses);
}

// The quick-cash keys the pay pad offers, in minor units, ascending (ADR-0105).
//
// The published list once `applyLocale` applies, and the compiled-in table for that currency until it
// does. The fallback is the same never-blank contract as `DEFAULT_FLOOR` and `DEFAULT_CURRENCY`: a
// till whose locale has not synced keeps the keys it had, and the published list replaces them
// wholesale — including with an empty list, which is a store saying "exact amount only" rather than
// a read that has not happened.
export function cashDenominations(): readonly number[] {
  return state.cashDenominations ?? fallbackQuickCash(storeCurrency());
}

// What this store's cash rounds to, in minor units, or `null` for a country that rounds nothing
// (ADR-0105). No compiled-in fallback table behind it, unlike the quick-cash keys: guessing a
// country's coinage would have a till round a guest's money to an increment nobody published.
export function cashRoundingIncrement(): number | null {
  return state.cashRoundingIncrement;
}

// How many decimal places this store's currency has (ADR-0134): the published answer once
// `applyLocale` applies, and the compiled-in one for that currency until it does — the same
// never-blank contract `cashDenominations` keeps. `null` for a currency neither names.
export function currencyExponent(): number | null {
  return state.currencyExponent ?? fallbackExponent(storeCurrency());
}

// One whole unit of the store's currency in minor units, or `null` while its decimals are not known.
export function wholeUnit(): number | null {
  const exponent = currencyExponent();
  return exponent === null ? null : 10 ** exponent;
}

// How this store's country writes a number (ADR-0136): the published answer once `applyLocale`
// lands, and the widespread `1,234.50` convention until it does — the same never-blank contract
// `cashDenominations` and `currencyExponent` keep.
//
// Unlike the exponent, this cannot be caught out by a falsy published value: `0 ?? x` is `0`, which
// is how a published zero exponent beat a correct fallback, but an object is either there or it is
// not.
export function numberFormat(): NumberFormat {
  return state.numberFormat ?? FALLBACK_NUMBER_FORMAT;
}

// Everything `formatMoney` needs, bound to this store — the one place the two halves are paired, so
// no screen can draw a figure with one store's decimals and another store's marks.
export function moneyStyle(): MoneyStyle {
  return { exponent: currencyExponent(), format: numberFormat() };
}

// An amount as this store writes it. The screens' entry point, and the reason `formatMoney` takes
// the exponent as an argument: binding it in one place means no screen can render a price without
// it, and none of them has to know the number.
export function formatAmount(m: Money): string {
  return formatMoney(m, moneyStyle());
}

// What a cashier typed, in minor units, or `null` when it is not a figure the till can send. The
// twin of `formatAmount`, and the half that matters most: this is the *input* path, where a wrong
// exponent does not merely look wrong — it sends a different amount of money.
export function parseAmount(text: string): number | null {
  return parseWhole(text, currencyExponent());
}

// Applies the store's money settings (ADR-0105), from the engine's read. A failed read leaves the
// previous keys in place, so a blip does not strand a cashier with one button mid-service.
export function applyLocale(response: LocaleResponse): void {
  setState("cashDenominations", response.cash_denominations);
  setState("cashRoundingIncrement", response.cash_rounding_increment);
  setState("currencyExponent", response.currency_exponent);
  setState("numberFormat", response.number_format);
  adoptStoreLanguage(response.display_language);
}

// Applies the store's published button plan (ADR-0066, C4). An empty plan is a real answer — the
// console has laid nothing out, and the screen falls back to the flat price book.
export function applyLayout(response: LayoutResponse): void {
  setState("layout", response.categories);
}

// The reasons a void, a comp or a refund may cite, from the edge's live session (ADR-0115).
export function applyReasonCodes(response: ReasonCodesResponse): void {
  setState("reasonCodes", response.reasons);
}

// The entries a picker may offer for one action (a `REASON_ACTION_*` wire name).
//
// Filtered on `applies_to`, which is the whole point of tagging an entry per action: `OUT_OF_STOCK`
// is a real, active reason for refusing a guest's order and is **not** one for voiding, so offering
// it on the void picker would produce a refusal the operator cannot act on. The edge asks the same
// question before it writes the event, so this filter agrees with the authority rather than
// duplicating a rule.
export function reasonsFor(action: string): ReasonCodeEntry[] {
  return state.reasonCodes.filter((reason) => reason.applies_to.includes(action));
}
