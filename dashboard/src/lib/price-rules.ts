// Channel price rules ([ADR-0292](../../../docs/adr/0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md)):
// what the Channel prices screen needs that is not drawing.
//
// - **The form a rule is edited in**, and the `PUT` body it saves as: only the figure its mode
//   takes, so the cloud never sees a stray field.
// - **The derived prices** are not reckoned here: POS Cloud prices the draft rule through `pos-core`
//   (`POST /admin/catalog/quote/drafts`, `./draft-quote.ts`); `previewRows` only lays its answer out
//   beside the placements' typed prices, which say which price was typed for the channel and wins.
//
// Nothing here is personal data: channel tokens, catalog ids and figures.

import type { MenuPriceRule, PriceRuleBody } from "../api/price-rules";
import type { DraftsQuoteView } from "../api/quote";
import type { MenuPlacement, Money } from "../api/schemas";
import type { MessageKey } from "../i18n";

/** The adjustments a rule can make, in the order the form offers them. */
export const ADJUST_MODES = [
  "PRICE_ADJUST_MODE_NONE",
  "PRICE_ADJUST_MODE_PLUS_AMOUNT",
  "PRICE_ADJUST_MODE_PLUS_PERCENT",
] as const;

/** One of [`ADJUST_MODES`]. */
export type AdjustMode = (typeof ADJUST_MODES)[number];

/** Each adjustment's label key. */
export const ADJUST_MODE_LABEL: Readonly<Record<AdjustMode, MessageKey>> = {
  PRICE_ADJUST_MODE_NONE: "priceRules.mode.NONE",
  PRICE_ADJUST_MODE_PLUS_AMOUNT: "priceRules.mode.PLUS_AMOUNT",
  PRICE_ADJUST_MODE_PLUS_PERCENT: "priceRules.mode.PLUS_PERCENT",
};

/** The largest share a rule may add or take, in basis points (the route's ±100 000). */
export const MAX_RULE_BPS = 100_000;

/** A rule as the form holds it. */
export interface RuleDraft {
  readonly channel: string;
  readonly base: string;
  readonly mode: AdjustMode;
  /** Minor units, signed, for `PLUS_AMOUNT`. */
  readonly amount: number | null;
  /** Basis points, signed, for `PLUS_PERCENT`. */
  readonly bps: number | null;
  /** Minor units; 0 for none. */
  readonly step: number | null;
}

/** A known adjustment, `UNSPECIFIED` and one a newer cloud sent read as `NONE`. */
export function adjustModeOf(token: string | null | undefined): AdjustMode {
  return (ADJUST_MODES as readonly string[]).includes(token ?? "") ? (token as AdjustMode) : "PRICE_ADJUST_MODE_NONE";
}

/** A new rule for `channel` following `base` at the same price. */
export function newRuleDraft(channel: string, base: string): RuleDraft {
  return { channel, base, mode: "PRICE_ADJUST_MODE_NONE", amount: null, bps: null, step: 0 };
}

/** A stored rule as the form holds it. */
export function draftFromRule(rule: MenuPriceRule): RuleDraft {
  return {
    channel: rule.sales_channel,
    base: rule.base_sales_channel,
    mode: adjustModeOf(rule.adjust_mode),
    amount: rule.amount ?? null,
    bps: rule.bps ?? null,
    step: rule.rounding_step ?? 0,
  };
}

/** The `PUT` body for a draft: only the figure its mode takes. */
export function bodyFromDraft(draft: RuleDraft): PriceRuleBody {
  return {
    base_sales_channel: draft.base,
    adjust_mode: draft.mode,
    ...(draft.mode === "PRICE_ADJUST_MODE_PLUS_AMOUNT" ? { amount: draft.amount ?? 0 } : {}),
    ...(draft.mode === "PRICE_ADJUST_MODE_PLUS_PERCENT" ? { bps: draft.bps ?? 0 } : {}),
    rounding_step: draft.step ?? 0,
  };
}

/** Why a draft cannot be saved, or `null`. The cloud's `422` is the final word. */
export type RuleGap =
  | "priceRules.gap.sameChannel"
  | "priceRules.gap.baseDerived"
  | "priceRules.gap.channelIsBase"
  | "priceRules.gap.figure"
  | "priceRules.gap.step";

/** The first thing in `draft` the cloud would refuse, given the menu's other rules. */
export function ruleGap(draft: RuleDraft, others: readonly MenuPriceRule[]): RuleGap | null {
  const rest = others.filter((rule) => rule.sales_channel !== draft.channel);
  if (draft.channel === draft.base) {
    return "priceRules.gap.sameChannel";
  }
  if (rest.some((rule) => rule.sales_channel === draft.base)) {
    return "priceRules.gap.baseDerived";
  }
  if (rest.some((rule) => rule.base_sales_channel === draft.channel)) {
    return "priceRules.gap.channelIsBase";
  }
  if (draft.mode === "PRICE_ADJUST_MODE_PLUS_AMOUNT" && (draft.amount === null || !Number.isSafeInteger(draft.amount))) {
    return "priceRules.gap.figure";
  }
  if (
    draft.mode === "PRICE_ADJUST_MODE_PLUS_PERCENT" &&
    (draft.bps === null || !Number.isInteger(draft.bps) || Math.abs(draft.bps) > MAX_RULE_BPS)
  ) {
    return "priceRules.gap.figure";
  }
  if (draft.step === null || !Number.isSafeInteger(draft.step) || draft.step < 0) {
    return "priceRules.gap.step";
  }
  return null;
}

/** One item's row in the preview. */
export interface PreviewRow {
  readonly menuItemId: string;
  /** The base channel's typed price, or `null` when the item has none there. */
  readonly base: Money | null;
  /** What the channel charges under the draft, as POS Cloud priced it; `null` before it has, or none. */
  readonly result: Money | null;
  /** Why: a typed price on the channel wins, the rule derived it, no base sells nothing, or a refusal. */
  readonly source: "derived" | "typed" | "noBase" | "refused" | "pending";
  /** The refusal's reason, for `refused`. */
  readonly reason?: string;
}

const typedOn = (placement: MenuPlacement, channel: string) =>
  placement.prices.find((price) => price.sales_channel === channel)?.unit_price ?? null;

/**
 * Each placement's row, from the drafts quote POS Cloud priced through `pos-core` (#1650) — the
 * console reckons no price itself — and the placement's typed prices, which say whether a price
 * was typed for the channel (and so wins) and what the base is.
 */
export function previewRows(
  placements: readonly MenuPlacement[],
  draft: RuleDraft,
  view: DraftsQuoteView | null,
): PreviewRow[] {
  return placements.map((placement) => {
    const base = typedOn(placement, draft.base);
    const quoted = view?.items.find((item) => item.menu_item_id === placement.menu_item_id);
    const row = { menuItemId: placement.menu_item_id, base };
    if (quoted === undefined) {
      return { ...row, result: null, source: "pending" };
    }
    const result = quoted.base_unit_price ?? null;
    if (quoted.line.refusal_reason !== undefined && result === null) {
      return { ...row, result, source: "refused", reason: quoted.line.refusal_reason };
    }
    if (result === null) {
      return { ...row, result, source: "noBase" };
    }
    return { ...row, result, source: typedOn(placement, draft.channel) === null ? "derived" : "typed" };
  });
}

/** A percentage as typed, `15`, `-10` or `2.5`, in basis points; `null` when it is not one. */
export function bpsFromTyped(typed: string): number | null {
  const match = /^([+-]?)(\d{1,4})(?:[.,](\d{1,2}))?$/.exec(typed.trim().replace("−", "-"));
  if (match === null) {
    return null;
  }
  const magnitude = Number.parseInt(match[2] ?? "0", 10) * 100 + Number.parseInt((match[3] ?? "").padEnd(2, "0"), 10);
  return magnitude > MAX_RULE_BPS ? null : match[1] === "-" ? -magnitude : magnitude;
}

/** Basis points as the percentage typed: `1500` is `15`, `-250` is `-2.5`. */
export function percentText(bps: number): string {
  const magnitude = Math.abs(bps);
  const fraction = magnitude % 100;
  const whole = `${bps < 0 ? "-" : ""}${Math.trunc(magnitude / 100)}`;
  return fraction === 0 ? whole : `${whole}.${String(fraction).padStart(2, "0").replace(/0$/, "")}`;
}
