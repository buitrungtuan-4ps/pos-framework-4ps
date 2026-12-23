// Channel price rules ([ADR-0292](../../../docs/adr/0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md)):
// what the Channel prices screen needs that is not drawing.
//
// - **The form a rule is edited in**, and the `PUT` body it saves as: only the figure its mode
//   takes, so the cloud never sees a stray field.
// - **The derived prices, as a preview.** `deriveChannelPrice` is the arithmetic of
//   `pos_core::menu::derive_channel_price` — the adjustment (a share rounded half away from zero to
//   the minor unit), then half up to the rounding step — in integer minor units, pinned by the same
//   cases its tests pin. A price typed on a placement for the channel wins over the rule, as the
//   compiler has it. The published menu is the record; when the cloud offers a quote that runs
//   `pos-core`, this preview reads it instead.
//
// Nothing here is personal data: channel tokens, catalog ids and figures.

import type { MenuPriceRule, PriceRuleBody } from "../api/price-rules";
import type { MenuPlacement } from "../api/schemas";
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

/** `minor × bps / 10 000`, rounded half away from zero, as `pos_core` rounds a share. */
function shareOf(minor: number, bps: number): number {
  const product = BigInt(minor) * BigInt(bps);
  const quotient = product / 10_000n;
  const remainder = product % 10_000n;
  const magnitude = remainder < 0n ? -remainder : remainder;
  const sign = remainder < 0n ? -1n : remainder > 0n ? 1n : 0n;
  return Number(magnitude * 2n >= 10_000n ? quotient + sign : quotient);
}

/** `value` rounded half up to a multiple of `step`; unchanged for a step of zero or less. */
function roundToStep(value: number, step: number): number {
  if (step <= 0) {
    return value;
  }
  const remainder = ((value % step) + step) % step;
  const down = value - remainder;
  return remainder * 2 >= step ? down + step : down;
}

/**
 * The price `baseMinor` becomes under `draft`, in minor units, or `null` when it would be below
 * zero (a channel never sells at a negative price).
 */
export function deriveChannelPrice(baseMinor: number, draft: Pick<RuleDraft, "mode" | "amount" | "bps" | "step">): number | null {
  const adjusted =
    draft.mode === "PRICE_ADJUST_MODE_PLUS_AMOUNT"
      ? baseMinor + (draft.amount ?? 0)
      : draft.mode === "PRICE_ADJUST_MODE_PLUS_PERCENT"
        ? baseMinor + shareOf(baseMinor, draft.bps ?? 0)
        : baseMinor;
  const stepped = roundToStep(adjusted, draft.step ?? 0);
  return stepped < 0 ? null : stepped;
}

/** One item's row in the preview. */
export interface PreviewRow {
  readonly menuItemId: string;
  /** The base channel's typed price, or `null` when the item has none there. */
  readonly base: number | null;
  /** What the channel charges: the typed price when there is one, else the derived one. */
  readonly result: number | null;
  /** Why: a typed price on the channel wins, a missing base sells nothing, a negative is refused. */
  readonly source: "derived" | "typed" | "noBase" | "belowZero";
  readonly currency: string | null;
}

const typedOn = (placement: MenuPlacement, channel: string) =>
  placement.prices.find((price) => price.sales_channel === channel)?.unit_price ?? null;

/** Each placement's price on the draft's channel, and where it comes from. */
export function previewRows(placements: readonly MenuPlacement[], draft: RuleDraft): PreviewRow[] {
  return placements.map((placement) => {
    const base = typedOn(placement, draft.base);
    const own = typedOn(placement, draft.channel);
    if (own !== null) {
      return {
        menuItemId: placement.menu_item_id,
        base: base?.amount_minor ?? null,
        result: own.amount_minor,
        source: "typed",
        currency: own.currency_code,
      };
    }
    if (base === null) {
      return { menuItemId: placement.menu_item_id, base: null, result: null, source: "noBase", currency: null };
    }
    const derived = deriveChannelPrice(base.amount_minor, draft);
    return {
      menuItemId: placement.menu_item_id,
      base: base.amount_minor,
      result: derived,
      source: derived === null ? "belowZero" : "derived",
      currency: base.currency_code,
    };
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
