// The item form's price (UX Phase 2): the item's price on one menu, as a default price typed in the
// currency's own unit (đồng for VND) and a price of its own for each channel that differs.
//
// It writes the menu's placement through the same routes the menu screen's price sheet uses
// (`createPlacement`, `updatePlacement`, ADR-0066), so the two screens show one price. What a store
// charges changes when the menu is applied, as before; the hint says so.

import { createEffect, createMemo, createSignal, For, Show, type Accessor } from "solid-js";

import { api } from "../../api/client";
import type { CatalogItem, Menu, MenuPlacement } from "../../api/schemas";
import { CurrencyField } from "../../components/currency-field";
import { MoneyField, SelectField } from "../../components/ui";
import { t } from "../../i18n";
import { SALES_CHANNELS, channelLabel } from "../../lib/channels";
import { formField, moveForm } from "../../lib/edit-form";
import { withStaleReload } from "../../lib/errors";
import { joinPrices, type PriceForm, samePrices, splitPrices } from "../../lib/item-price";
import { createCurrencyChoice } from "../../lib/starting-currency";
import { formatAmount } from "../../state/money";

/** The drawer's draft of the open item's price, read from its menu each time an item is opened. */
export function createPriceDraft(item: Accessor<CatalogItem | null>, tenant: Accessor<string>) {
  const [menus, setMenus] = createSignal<Menu[]>([]);
  const [menuId, setMenuId] = createSignal("");
  const [placement, setPlacement] = createSignal<MenuPlacement | null>(null);
  // The currency of the price it has, or the one chosen here for its first; until then the chain's.
  const [currency, setCurrency, chain] = createCurrencyChoice();
  const [form, setForm] = createSignal<PriceForm>({ default: null, overrides: {} });

  const placedOn = async (menu: string) => {
    const opened = item();
    const placements = menu && opened ? await api.listPlacements(tenant(), menu) : [];
    return placements.find((row) => row.menu_item_id === opened?.menu_item_id) ?? null;
  };
  /** Reads `menu`'s placement of the open item into the form. */
  const readMenu = async (menu: string) => {
    setMenuId(menu);
    const found = await placedOn(menu);
    setPlacement(found);
    setCurrency(found?.prices[0]?.unit_price.currency_code ?? "");
    setForm(splitPrices(found?.prices ?? [], SALES_CHANNELS));
  };
  const setDefault = (amount: number | null) => setForm({ ...form(), default: amount });

  // By the item's id: an item saved again is another object, and its price is still being typed.
  const openId = createMemo(() => item()?.menu_item_id ?? null);
  createEffect(() => {
    if (openId() === null) {
      return;
    }
    void api
      .listMenus(tenant())
      .then(async (all) => {
        const active = all.filter((menu) => menu.status === "active");
        // The price first: a currency chosen before it was read would be lost to it.
        await readMenu(active[0]?.menu_id ?? "");
        setMenus(active);
      })
      .catch(() => setMenus([]));
  });

  const priceOf = (row: MenuPlacement) => splitPrices(row.prices, SALES_CHANNELS);
  const money = (amount: number | null) => (amount === null ? "—" : formatAmount({ amount_minor: amount, currency_code: currency() }));
  const fields = [
    formField<MenuPlacement, number | null>("catalog.itemPriceDefault", () => form().default, setDefault, (row) => priceOf(row).default, money),
    formField<MenuPlacement, PriceForm["overrides"]>(
      "catalog.itemPricePerChannel",
      () => form().overrides,
      (overrides) => setForm({ ...form(), overrides }),
      (row) => priceOf(row).overrides,
      (overrides) => Object.entries(overrides).map(([channel, amount]) => `${channelLabel(channel)} ${money(amount)}`).join(", "),
    ),
  ];
  const prices = () => joinPrices(form(), currency(), SALES_CHANNELS);

  return {
    menus,
    menuId,
    readMenu,
    currency,
    setCurrency,
    /** Whether the form asks which currency: a first price, in a chain that does not answer by itself. */
    asksCurrency: () => (placement()?.prices.length ?? 0) === 0 && chain() === "",
    form,
    setDefault,
    /** Whether the form changed the price on the chosen menu. */
    dirty: () => !samePrices(prices(), placement()?.prices ?? []),
    setChannel: (channel: string, amount: number | null) => {
      const overrides = { ...form().overrides };
      if (amount === null || amount === form().default) {
        delete overrides[channel];
      } else {
        overrides[channel] = amount;
      }
      setForm({ ...form(), overrides });
    },
    /** Writes the menu's placement of the item, when the form changed it. */
    save: async (): Promise<void> => {
      const opened = item();
      const menu = menuId();
      if (!opened || !menu) {
        return;
      }
      const current = placement();
      if (current === null) {
        if (prices().length > 0) {
          await api.createPlacement(tenant(), menu, opened.menu_item_id, prices(), true, null);
        }
        return;
      }
      if (!samePrices(prices(), current.prices)) {
        const write = () =>
          api.updatePlacement(
            tenant(),
            menu,
            opened.menu_item_id,
            current.etag,
            prices(),
            current.available,
            current.menu_section_id,
          );
        // Repriced elsewhere since it was read: what is typed stays, and the refusal says theirs.
        const reload = async () => {
          const found = await placedOn(menu);
          setPlacement(found);
          return found === null ? "" : moveForm(fields, current, found);
        };
        await withStaleReload(write, reload, t("catalog.stale"));
      }
    },
  };
}

export function ItemPriceFields(props: { draft: ReturnType<typeof createPriceDraft> }) {
  const draft = props.draft;
  return (
    <div class="flex flex-col gap-3" data-testid="item-price">
      <p class="text-sm font-medium text-ink">{t("catalog.itemPrice")}</p>
      <Show
        when={draft.menus().length > 0}
        fallback={<p class="text-xs text-ink-muted">{t("catalog.itemPriceNoMenu")}</p>}
      >
        <SelectField
          label={t("catalog.itemPriceMenu")}
          value={draft.menuId()}
          options={draft.menus().map((menu) => ({ value: menu.menu_id, label: menu.name }))}
          onChange={(menu) => void draft.readMenu(menu)}
        />
        <Show when={draft.asksCurrency()}>
          <CurrencyField value={draft.currency()} onChange={draft.setCurrency} />
        </Show>
        <Show when={draft.currency()}>
          <MoneyField
            label={t("catalog.itemPriceDefault")}
            currencyCode={draft.currency()}
            value={draft.form().default}
            onChange={draft.setDefault}
          />
          <details class="rounded-token border border-line p-2">
            <summary class="cursor-pointer text-sm text-ink">{t("catalog.itemPricePerChannel")}</summary>
            <p class="my-2 text-xs text-ink-muted">{t("catalog.itemPricePerChannelHint")}</p>
            <div class="grid gap-2">
              <For each={SALES_CHANNELS}>
                {(channel) => (
                  <MoneyField
                    label={channelLabel(channel)}
                    currencyCode={draft.currency()}
                    value={
                      channel in draft.form().overrides
                        ? (draft.form().overrides[channel] ?? null)
                        : draft.form().default
                    }
                    onChange={(amount) => draft.setChannel(channel, amount)}
                  />
                )}
              </For>
            </div>
          </details>
        </Show>
        <p class="text-xs text-ink-muted">{t("catalog.itemPriceApplyHint")}</p>
      </Show>
    </div>
  );
}
