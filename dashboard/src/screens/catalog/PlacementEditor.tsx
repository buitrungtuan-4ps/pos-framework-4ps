// The placement editor drawer of the Menus sub-screen: one item on one menu, its section, its price
// per channel, whether it is for sale, the weekly windows it is sold in (ADR-0292 decision 3), and
// its own price on a delivery app's price list (ADR-0302 decision 1).
// Its own component so each open starts from the placement it was opened on, and so the screen
// that lists placements does not also carry every field of the form.

import { createSignal, For } from "solid-js";

import { api } from "../../api/client";
import type { ChannelPrice, MenuPlacement, MenuSection } from "../../api/schemas";
import { t } from "../../i18n";
import { CheckboxField, ComboboxField, MoneyField, SelectField, Button } from "../../components/ui";
import { Drawer } from "../../components/kit";
import { CurrencyField } from "../../components/currency-field";
import { toast } from "../../components/Toast";
import { SALES_CHANNELS, channelLabel, isKnownChannel } from "../../lib/channels";
import { listPriceDrafts, listPricesFrom, type ListPrice, type ListPriceDraft } from "../../lib/list-prices";
import { saleWindowDrafts, saleWindowsFrom, type SaleWindow, type SaleWindowDraft } from "../../lib/sale-windows";
import { createCurrencyChoice } from "../../lib/starting-currency";
import { emptyPriceSheet, errorMessage, isStale } from "./shared";
import { ListPrices } from "./ListPrices";
import { SaleWindows } from "./SaleWindows";

/** What the drawer is open on: a placement to edit, or `null` to add one. */
export interface PlacementTarget {
  readonly placement: MenuPlacement | null;
}

interface PlacementItem {
  readonly menu_item_id: string;
  readonly name: string;
  readonly name_translations: Record<string, string>;
}

/** The sheet's prices as wire rows: the known channels in editor order, then any a newer cloud priced. */
function pricesFromSheet(sheet: Record<string, number | null>, currency: string): ChannelPrice[] {
  const prices: ChannelPrice[] = [];
  for (const channel of [...SALES_CHANNELS, ...Object.keys(sheet).filter((c) => !isKnownChannel(c))]) {
    const amount = sheet[channel] ?? null;
    if (amount !== null) {
      prices.push({ sales_channel: channel, unit_price: { currency_code: currency, amount_minor: amount } });
    }
  }
  return prices;
}

/** The price sheet and currency a placement was read with; no currency when it has no price. */
function sheetOf(placement: MenuPlacement | null): { sheet: Record<string, number | null>; currency: string } {
  const sheet = emptyPriceSheet();
  let currency = "";
  for (const price of placement?.prices ?? []) {
    if (price.sales_channel) {
      sheet[price.sales_channel] = price.unit_price.amount_minor;
      currency = price.unit_price.currency_code;
    }
  }
  return { sheet, currency };
}

/**
 * What a save sends: the channel prices, the sale windows and the list prices in the placement's
 * currency, or the first reason POS Cloud would refuse it (no item, a window, a list price).
 */
function placementWrite(
  item: string,
  sheet: Record<string, number | null>,
  currency: string,
  windows: readonly SaleWindowDraft[],
  listPrices: readonly ListPriceDraft[],
): { prices: ChannelPrice[]; windows: SaleWindow[]; listed: ListPrice[] } | { error: string } {
  const sold = item ? saleWindowsFrom(windows) : { error: t("catalog.itemRequired") };
  if ("error" in sold) {
    return sold;
  }
  const code = currency.trim();
  if (code === "" && (listPrices.length > 0 || Object.values(sheet).some((amount) => amount !== null))) {
    return { error: t("fees.pickCurrency") };
  }
  const listed = listPricesFrom(listPrices, code);
  return listed ? { prices: pricesFromSheet(sheet, code), windows: sold.windows, listed } : { error: t("listPrices.invalid") };
}

/** One price per known channel, in the placement's currency. */
function PriceSheetFields(props: {
  currency: string;
  sheet: Record<string, number | null>;
  onChange: (sheet: Record<string, number | null>) => void;
}) {
  const setChannelAmount = (channel: string, amount: number | null) =>
    props.onChange({ ...props.sheet, [channel]: amount });
  return (
    <div>
      <p class="mb-1 text-sm font-medium text-ink">{t("catalog.prices")}</p>
      <p class="mb-3 text-xs text-ink-muted">{t("catalog.pricesHint")}</p>
      <div class="grid gap-3">
        <For each={SALES_CHANNELS}>
          {(channel) => (
            <MoneyField
              data-step="setChannelAmount"
              label={channelLabel(channel)}
              currencyCode={props.currency}
              value={props.sheet[channel] ?? null}
              onChange={(amount) => setChannelAmount(channel, amount)}
            />
          )}
        </For>
      </div>
    </div>
  );
}

export function PlacementEditor(props: {
  target: PlacementTarget;
  tenantId: string;
  menuId: string;
  items: readonly PlacementItem[];
  sections: readonly MenuSection[];
  busy: boolean;
  setBusy: (busy: boolean) => void;
  onClose: () => void;
  onSaved: () => Promise<void>;
}) {
  // Read once: the screen mounts the editor afresh for each open, on the placement it was opened on.
  const opened = props.target.placement;
  const read = sheetOf(opened);
  const [item, setItem] = createSignal(opened?.menu_item_id ?? "");
  const [currency, setCurrency] = createCurrencyChoice(read.currency);
  const [section, setSection] = createSignal(opened?.menu_section_id ?? "");
  const [available, setAvailable] = createSignal(opened?.available ?? true);
  const [priceSheet, setPriceSheet] = createSignal(read.sheet);
  const [windows, setWindows] = createSignal(saleWindowDrafts(opened?.availability));
  const [listPrices, setListPrices] = createSignal(listPriceDrafts(opened?.list_prices));

  const savePlacement = async () => {
    const write = placementWrite(item(), priceSheet(), currency(), windows(), listPrices());
    if ("error" in write) {
      toast.error(write.error);
      return;
    }
    props.setBusy(true);
    try {
      if (opened) {
        await api.updatePlacement(props.tenantId, props.menuId, item(), opened.etag, write.prices, available(), section() || null, write.windows, write.listed);
      } else {
        // A placement's identity is the `(menu, item)` pair chosen here, so adding an item already
        // on the menu is refused rather than repricing it — and since the per-channel prices are the
        // price-change journal (ADR-0069), that overwrite left no `before` behind (ADR-0095).
        await api.createPlacement(props.tenantId, props.menuId, item(), write.prices, available(), section() || null, write.windows, write.listed);
      }
      toast.ok(t("catalog.placementSaved"));
      props.onClose();
      await props.onSaved();
    } catch (caught) {
      toast.error(errorMessage(caught));
      // A stale copy is recovered by reloading, so the operator reopens what actually changed.
      if (isStale(caught)) {
        props.onClose();
        await props.onSaved();
      }
    } finally {
      props.setBusy(false);
    }
  };

  return (
    <Drawer
      open
      title={opened ? t("catalog.editPlacement") : t("catalog.addPlacement")}
      closeLabel={t("action.close")}
      onClose={() => props.onClose()}
      footer={
        <>
          <Button variant="secondary" onClick={() => props.onClose()}>
            {t("action.cancel")}
          </Button>
          <Button data-step="savePlacement" disabled={props.busy} onClick={() => void savePlacement()}>
            {t("catalog.savePlacement")}
          </Button>
        </>
      }
    >
      <div class="flex flex-col gap-4">
        <ComboboxField
          label={t("catalog.item")}
          value={item()}
          options={props.items.map((row) => ({
            value: row.menu_item_id,
            label: row.name,
            keywords: Object.values(row.name_translations),
          }))}
          onChange={setItem}
          placeholder={t("catalog.chooseItem")}
          searchLabel={t("catalog.searchItems")}
          emptyLabel={t("picker.noMatch")}
          // Which item a placement is for is fixed once it exists: changing it would be a
          // different placement, so an edit offers everything else and not this.
          disabled={opened !== null}
        />
        <CurrencyField value={currency()} onChange={setCurrency} />
        <SelectField
          label={t("catalog.section")}
          value={section()}
          options={props.sections.map((row) => ({ value: row.menu_section_id, label: row.name }))}
          onChange={setSection}
          placeholder={t("catalog.sectionNone")}
        />
        <PriceSheetFields currency={currency()} sheet={priceSheet()} onChange={setPriceSheet} />
        <CheckboxField label={t("catalog.availableLabel")} checked={available()} onChange={setAvailable} />
        <SaleWindows windows={windows()} onChange={setWindows} />
        <ListPrices prices={listPrices()} currency={currency()} onChange={setListPrices} />
      </div>
    </Drawer>
  );
}
