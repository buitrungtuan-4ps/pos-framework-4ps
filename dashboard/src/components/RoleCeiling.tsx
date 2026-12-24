// A role's discount ceiling, read and typed as money in the store's currency (ADR-0134, ADR-0135).
//
// The ceiling is stored as it always was: `discount_ceiling_minor`, a whole number of the currency's
// minor unit, and the edge compares a discount's amount with it. Nothing here changes that. What
// changes is the console: the field used to take the raw count of minor units, which reads right for
// the đồng and the yen and is a hundred times off for the rupee. It is now typed and shown in the
// currency of the store chosen in the top bar, with that currency's decimals, and the table beside
// it reads it the same way. A role is the tenant's, not the store's: a store in another currency
// reads the same number of its own minor units, and the caption says so. Before the store's
// currency is known, or with no store chosen, the field falls back to minor units, as before.

import { type Accessor, createEffect, createSignal, on } from "solid-js";

import { api } from "../api/client";
import { t } from "../i18n";
import { storeCurrency } from "../lib/fees";
import { formatMinor, parseMoney } from "../lib/format";
import { exponentFor, formatAmount } from "../state/money";
import { storeId, tenantId } from "../state/session";
import { TextField } from "./ui";

/**
 * What the ceiling box holds: a figure the wire can take (`null` is no ceiling configured, which an
 * empty box is the only way to say), or text that is not one.
 */
export type CeilingDraft = { minor: number | null } | { invalid: true };

/** An empty box: no ceiling configured. */
export const NO_CEILING: CeilingDraft = { minor: null };

/** The box for a role's stored ceiling. */
export function ceilingDraft(minor: number | null | undefined): CeilingDraft {
  return { minor: minor ?? null };
}

/** How many decimals the ceiling is typed with: the currency's, or none in minor units. */
function exponentOf(currency: string | null): number {
  return currency === null ? 0 : exponentFor(currency);
}

/**
 * Typed text as a ceiling. Empty is no ceiling; anything else must be a non-negative amount with no
 * more decimals than the currency has. A figure is refused rather than rounded or salvaged, as every
 * money field here refuses one.
 */
export function readCeiling(text: string, currency: string | null): CeilingDraft {
  if (text.trim() === "") {
    return NO_CEILING;
  }
  const minor = parseMoney(text, exponentOf(currency));
  return minor === null ? { invalid: true } : { minor };
}

/** Why the box is refused, in the terms it is typed in. */
export function ceilingInvalidMessage(currency: string | null): string {
  return currency === null
    ? t("people.roleCeilingInvalid")
    : t("people.roleCeilingInvalidMoney", { currency });
}

/** A role's ceiling for its row in the role table: money where the currency is known. */
export function ceilingLabel(minor: number | null | undefined, currency: string | null): string {
  if (minor === null || minor === undefined) {
    return t("people.roleCeilingNone");
  }
  return currency === null
    ? t("people.roleCeilingMinor", { amount: formatMinor(minor, 0) })
    : formatAmount({ currency_code: currency, amount_minor: minor });
}

/**
 * The currency the top-bar store bills in, from its published config: `null` with no store chosen,
 * before the read answers, or when it fails or names none. A failed read costs the money format, not
 * the screen.
 */
export function useStoreCurrency(): Accessor<string | null> {
  const [currency, setCurrency] = createSignal<string | null>(null);
  createEffect(() => {
    const tenant = tenantId();
    const store = storeId();
    setCurrency(null);
    if (!tenant || !store) {
      return;
    }
    void (async () => {
      try {
        const config = await api.effectiveConfig(tenant, store);
        if (storeId() === store) {
          setCurrency(storeCurrency(config));
        }
      } catch {
        // The fallback stands: minor units.
      }
    })();
  });
  return currency;
}

/** The box's label, naming the currency it is typed in. */
function fieldLabel(currency: string | null): string {
  return currency === null ? t("people.roleCeiling") : t("people.roleCeilingIn", { currency });
}

/** The box's caption: in minor units, or in the store's currency and what another store reads. */
function fieldHint(currency: string | null): string {
  return currency === null ? t("people.roleCeilingCaption") : t("people.roleCeilingCaptionMoney", { currency });
}

/**
 * The ceiling box. Shows the stored figure in the currency's own format and, while the operator
 * types, what they typed; a figure typed before the currency was known is read again once it is.
 */
export function RoleCeilingField(props: {
  currency: string | null;
  value: CeilingDraft;
  onChange: (draft: CeilingDraft) => void;
}) {
  const [typed, setTyped] = createSignal<string | null>(null);
  let emitted: CeilingDraft | undefined;
  const emit = (draft: CeilingDraft) => {
    emitted = draft;
    props.onChange(draft);
  };
  // A value the screen set (a role opened, the drawer reset) replaces whatever was typed.
  createEffect(on(() => props.value, (value) => value !== emitted && setTyped(null)));
  createEffect(
    on(
      () => props.currency,
      (currency) => {
        const text = typed();
        if (text !== null) {
          emit(readCeiling(text, currency));
        }
      },
      { defer: true },
    ),
  );
  const shown = () => {
    const text = typed();
    if (text !== null) {
      return text;
    }
    const value = props.value;
    return "minor" in value && value.minor !== null ? formatMinor(value.minor, exponentOf(props.currency)) : "";
  };
  return (
    <TextField
      label={fieldLabel(props.currency)}
      value={shown()}
      onInput={(text) => {
        setTyped(text);
        emit(readCeiling(text, props.currency));
      }}
      placeholder={t("people.roleCeilingPlaceholder")}
      hint={fieldHint(props.currency)}
    />
  );
}
