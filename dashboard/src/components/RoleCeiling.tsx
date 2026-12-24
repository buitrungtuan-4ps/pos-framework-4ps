// A role's discount ceiling, one per currency (ADR-0303), each typed and shown as money in its own
// currency's decimals (ADR-0134, ADR-0135).
//
// A role is the tenant's and its stores can bill in different currencies, so it carries a ceiling
// per currency (`discount_ceilings`), and a store's roster takes the one for its own currency. The
// older single figure (`discount_ceiling_minor`) is the ceiling in any currency the list does not
// name: shown here in minor units and cleared, never newly set. The editor offers a row for every
// currency the role names and for the top-bar store's, and adds one for any currency the platform
// knows. An empty row is no entry for that currency.

import { type Accessor, createEffect, createSignal, For, Show } from "solid-js";

import { api } from "../api/client";
import type { Money, RoleTemplate } from "../api/schemas";
import { t } from "../i18n";
import { storeCurrency } from "../lib/fees";
import { formatMinor } from "../lib/format";
import { exponentFor, formatAmount, knownCurrencies, parseAmount } from "../state/money";
import { storeId, tenantId } from "../state/session";
import { FormField } from "./kit";
import { Button, SelectField, TextField } from "./ui";

/** One currency's row in the editor: its code and what the box holds. */
export interface CeilingRow {
  readonly currency: string;
  readonly text: string;
}

/** What the ceiling editor holds: the rows by currency and the older single figure, if any. */
export interface CeilingsDraft {
  readonly rows: readonly CeilingRow[];
  readonly fallbackMinor: number | null;
}

/** A new role: no rows yet and no single figure. */
export const NO_CEILINGS: CeilingsDraft = { rows: [], fallbackMinor: null };

/** What a role's ceilings go to the server as, or the currency whose box cannot be read. */
export type CeilingsRead =
  | { discount_ceilings: Money[]; discount_ceiling_minor: number | null }
  | { invalid: string };

type RoleCeilings = Pick<RoleTemplate, "discount_ceilings" | "discount_ceiling_minor">;

/** The editor for a stored role: a row per currency it names, its figure shown as money. */
export function ceilingsDraft(role: RoleCeilings): CeilingsDraft {
  return {
    rows: role.discount_ceilings.map((ceiling) => ({
      currency: ceiling.currency_code,
      text: formatMinor(ceiling.amount_minor, exponentFor(ceiling.currency_code)),
    })),
    fallbackMinor: role.discount_ceiling_minor ?? null,
  };
}

/** The draft with an empty row for `currency`, unless it has one already. */
export function withCurrency(draft: CeilingsDraft, currency: string | null): CeilingsDraft {
  if (currency === null || draft.rows.some((row) => row.currency === currency)) {
    return draft;
  }
  return { ...draft, rows: [...draft.rows, { currency, text: "" }] };
}

/**
 * The draft as the server takes it. An empty box is no entry; anything else must be a non-negative
 * amount with no more decimals than its currency has, refused rather than rounded.
 */
export function readCeilings(draft: CeilingsDraft): CeilingsRead {
  const ceilings: Money[] = [];
  for (const row of draft.rows) {
    if (row.text.trim() === "") {
      continue;
    }
    const minor = parseAmount(row.text, row.currency);
    if (minor === null) {
      return { invalid: row.currency };
    }
    ceilings.push({ currency_code: row.currency, amount_minor: minor });
  }
  ceilings.sort((a, b) => a.currency_code.localeCompare(b.currency_code));
  return { discount_ceilings: ceilings, discount_ceiling_minor: draft.fallbackMinor };
}

/** Why a box is refused, in the currency it is typed in. */
export function ceilingInvalidMessage(currency: string): string {
  return t("people.roleCeilingInvalidMoney", { currency });
}

/** A role's ceilings for its row in the role table: each as money, then the single figure. */
export function ceilingLabel(role: RoleCeilings): string {
  const parts = role.discount_ceilings.map(formatAmount);
  if (role.discount_ceiling_minor !== null && role.discount_ceiling_minor !== undefined) {
    parts.push(t("people.roleCeilingOther", { amount: formatMinor(role.discount_ceiling_minor, 0) }));
  }
  return parts.length === 0 ? t("people.roleCeilingNone") : parts.join(" · ");
}

/** What a role's ceiling sorts by: what a store in `currency` reads, the way the roster reads it. */
export function ceilingSortValue(role: RoleCeilings, currency: string | null): number {
  const own = role.discount_ceilings.find((ceiling) => ceiling.currency_code === currency);
  return own?.amount_minor ?? role.discount_ceiling_minor ?? -1;
}

/**
 * The currency the top-bar store bills in, from its published config: `null` with no store chosen,
 * before the read answers, or when it fails or names none.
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
        // No row is offered for the store's currency; the others stand.
      }
    })();
  });
  return currency;
}

/** The older single figure, in minor units, with the one thing left to do with it: clear it. */
function FallbackRow(props: { minor: number; onClear: () => void }) {
  return (
    <div class="flex flex-wrap items-center justify-between gap-2">
      <p class="text-sm text-ink">
        {t("people.roleCeilingOther", { amount: formatMinor(props.minor, 0) })}
        <span class="block text-ink-muted">{t("people.roleCeilingOtherCaption")}</span>
      </p>
      <Button variant="secondary" onClick={() => props.onClear()}>
        {t("people.roleCeilingClearOther")}
      </Button>
    </div>
  );
}

/** A picker that adds a row for a currency the platform knows and the draft has no row for. */
function AddCurrency(props: { value: CeilingsDraft; onChange: (draft: CeilingsDraft) => void }) {
  const addable = () =>
    knownCurrencies()
      .filter((code) => !props.value.rows.some((row) => row.currency === code))
      .map((code) => ({ value: code, label: code }));
  return (
    <Show when={addable().length > 0}>
      <SelectField
        label={t("people.roleCeilingAdd")}
        value=""
        options={addable()}
        placeholder={t("people.roleCeilingAddPlaceholder")}
        onChange={(code) => code && props.onChange(withCurrency(props.value, code))}
      />
    </Show>
  );
}

/**
 * The ceiling editor: a box per currency, the single figure with a way to clear it, and a picker
 * that adds a currency. The top-bar store's currency gets a row as soon as it is known.
 */
export function RoleCeilingsField(props: {
  storeCurrency: string | null;
  value: CeilingsDraft;
  onChange: (draft: CeilingsDraft) => void;
}) {
  createEffect(() => {
    const next = withCurrency(props.value, props.storeCurrency);
    if (next !== props.value) {
      props.onChange(next);
    }
  });
  const setText = (currency: string, text: string) =>
    props.onChange({
      ...props.value,
      rows: props.value.rows.map((row) => (row.currency === currency ? { currency, text } : row)),
    });
  return (
    <FormField label={t("people.roleCeiling")}>
      <div class="flex flex-col gap-3">
        <p class="text-sm text-ink-muted">{t("people.roleCeilingsCaption")}</p>
        <For each={props.value.rows}>
          {(row) => (
            <TextField
              label={t("people.roleCeilingIn", { currency: row.currency })}
              value={row.text}
              onInput={(text) => setText(row.currency, text)}
              placeholder={t("people.roleCeilingPlaceholder")}
            />
          )}
        </For>
        <Show when={props.value.fallbackMinor !== null}>
          <FallbackRow
            minor={props.value.fallbackMinor ?? 0}
            onClear={() => props.onChange({ ...props.value, fallbackMinor: null })}
          />
        </Show>
        <AddCurrency value={props.value} onChange={props.onChange} />
      </div>
    </FormField>
  );
}
