// The price-list rows of the placement editor (ADR-0302 decision 1): a delivery app's own price for
// this item, on the list its connection names. No rows is the default: the list's rule, else the
// channel's price, applies.

import { Index } from "solid-js";

import { t } from "../../i18n";
import { Button, MoneyField, SelectField, TextField } from "../../components/ui";
import { SALES_CHANNELS, channelLabel } from "../../lib/channels";
import { MOST_LIST_PRICES, newListPrice, type ListPriceDraft } from "../../lib/list-prices";

export function ListPrices(props: {
  prices: readonly ListPriceDraft[];
  currency: string;
  onChange: (prices: ListPriceDraft[]) => void;
}) {
  const update = (index: number, change: Partial<ListPriceDraft>) =>
    props.onChange(props.prices.map((draft, at) => (at === index ? { ...draft, ...change } : draft)));
  return (
    <fieldset class="flex flex-col gap-3">
      <legend class="mb-1 text-sm font-medium text-ink">{t("listPrices.title")}</legend>
      <p class="text-xs text-ink-muted">{t("listPrices.hint")}</p>
      {/* By position, as the sale windows are: an edit replaces the draft under the cursor. */}
      <Index each={props.prices}>
        {(draft, index) => (
          <div
            class="grid gap-3 rounded border border-line p-3 sm:grid-cols-3"
            role="group"
            data-list-price={index}
            aria-label={t("listPrices.number", { number: index + 1 })}
          >
            <SelectField
              label={t("listPrices.channel")}
              value={draft().channel}
              options={SALES_CHANNELS.map((channel) => ({ value: channel, label: channelLabel(channel) }))}
              onChange={(channel) => update(index, { channel })}
            />
            <TextField
              label={t("listPrices.code")}
              value={draft().code}
              onInput={(code) => update(index, { code: code.trim().toUpperCase() })}
            />
            <MoneyField
              label={t("listPrices.price")}
              currencyCode={props.currency}
              value={draft().amount}
              onChange={(amount) => update(index, { amount })}
            />
            <div class="sm:col-span-3">
              <Button
                variant="danger-ghost"
                data-list-prices="remove"
                onClick={() => props.onChange(props.prices.filter((_, at) => at !== index))}
              >
                {t("listPrices.remove")}
              </Button>
            </div>
          </div>
        )}
      </Index>
      <div>
        <Button
          variant="secondary"
          data-list-prices="add"
          disabled={props.prices.length >= MOST_LIST_PRICES}
          onClick={() => props.onChange([...props.prices, newListPrice()])}
        >
          {t("listPrices.add")}
        </Button>
      </div>
    </fieldset>
  );
}
