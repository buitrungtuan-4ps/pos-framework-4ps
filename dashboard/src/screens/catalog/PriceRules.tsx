// The Channel prices tab (ADR-0292): a channel's prices follow a base channel's on a menu, plus an
// amount or a percentage, rounded to a step ("Delivery = dine-in + 15 %, rounded to 1,000"), so
// opening a channel or raising prices is one row rather than a price typed per item. A rule may
// instead price a delivery app's own price list under the channel ("Delivery for APP_A = dine-in
// + 20 %", ADR-0300), which the app's connection names on the Integrations screen.
//
// One card lists the menu's rules; a drawer writes one, showing every item's price on the channel
// as it will be: derived from the base, or the price typed on the placement for that channel, which
// wins (the drawer says which), or nothing where the item has no base price. Writes go through
// `PUT`/`DELETE /admin/catalog/menus/{menu_id}/price-rules/{channel}`; a store charges them once the
// menu is applied.

import { createEffect, createMemo, createSignal, For, on, Show } from "solid-js";

import { api } from "../../api/client";
import { deletePriceRule, listPriceRules, type MenuPriceRule, putPriceRule } from "../../api/price-rules";
import { MOST_DRAFT_ITEMS, type QuoteDraftsRequest, refusalReasonWords } from "../../api/quote";
import { createDraftQuote } from "../../lib/draft-quote";
import type { MenuPlacement, Money } from "../../api/schemas";
import { Banner, Button, Card, MoneyField, SelectField, TextField } from "../../components/ui";
import { ConfirmDialog, Drawer, EmptyState } from "../../components/kit";
import { toast } from "../../components/Toast";
import { t } from "../../i18n";
import { channelLabel, SALES_CHANNELS } from "../../lib/channels";
import { formatMinor } from "../../lib/format";
import {
  ADJUST_MODE_LABEL,
  ADJUST_MODES,
  type AdjustMode,
  bodyFromDraft,
  bpsFromTyped,
  draftFromRule,
  newRuleDraft,
  percentText,
  type PreviewRow,
  previewRows,
  type RuleDraft,
  ruleGap,
  sameKey,
} from "../../lib/price-rules";
import { createAdminResource, failureOf } from "../../lib/resource";
import { useStartingCurrency } from "../../lib/starting-currency";
import { exponentFor, formatAmount, parseAmount } from "../../state/money";
import { storeId, tenantId } from "../../state/session";
import { errorMessage } from "./shared";

/** What a rule prices: "Delivery", or "Delivery for APP_A" for a price list under it (ADR-0300). */
export function ruleTarget(channel: string, priceList: string): string {
  return priceList === "" ? channelLabel(channel) : t("priceRules.onList", { channel: channelLabel(channel), list: priceList });
}

/** "Dine-in + 15 %, rounded to 1,000 VND", the way the list and the drawer name a rule. */
export function ruleSentence(rule: RuleDraft, currency: string): string {
  const base = channelLabel(rule.base);
  const adjusted =
    rule.mode === "PRICE_ADJUST_MODE_PLUS_AMOUNT"
      ? t("priceRules.sentence.amount", {
          base,
          amount: `${(rule.amount ?? 0) < 0 ? "−" : "+"}${formatAmount({ currency_code: currency, amount_minor: Math.abs(rule.amount ?? 0) })}`,
        })
      : rule.mode === "PRICE_ADJUST_MODE_PLUS_PERCENT"
        ? t("priceRules.sentence.percent", { base, percent: percentText(rule.bps ?? 0) })
        : t("priceRules.sentence.same", { base });
  return (rule.step ?? 0) > 0
    ? t("priceRules.sentence.stepped", {
        rule: adjusted,
        step: formatAmount({ currency_code: currency, amount_minor: rule.step ?? 0 }),
      })
    : adjusted;
}

/** The preview table: each item's base price and what the channel charges, and why. */
function Preview(props: { rows: readonly PreviewRow[]; nameOf: (id: string) => string }) {
  const money = (value: Money | null) => (value === null ? "—" : formatAmount(value));
  const why = (row: PreviewRow): string => {
    switch (row.source) {
      case "typed":
        return t("priceRules.source.typed");
      case "noBase":
        return t("priceRules.source.noBase");
      case "channel":
        return t("priceRules.source.channel");
      case "refused":
        return refusalReasonWords(row.reason) ?? "";
      case "pending":
        return "";
      default:
        return t("priceRules.source.derived");
    }
  };
  return (
    <Show when={props.rows.length > 0} fallback={<p class="text-sm text-ink-muted">{t("priceRules.previewEmpty")}</p>}>
      <table class="w-full text-sm" data-preview="derived-prices">
        <thead>
          <tr class="text-start text-ink-muted">
            <th class="py-1">{t("priceRules.item")}</th>
            <th class="py-1 text-end">{t("priceRules.basePrice")}</th>
            <th class="py-1 text-end">{t("priceRules.channelPrice")}</th>
            <th class="py-1">{t("priceRules.why")}</th>
          </tr>
        </thead>
        <tbody>
          <For each={props.rows}>
            {(row) => (
              <tr class="border-t border-line" data-preview-row={row.menuItemId}>
                <td class="py-1">{props.nameOf(row.menuItemId)}</td>
                <td class="py-1 text-end tabular-nums">{money(row.base)}</td>
                <td class="py-1 text-end tabular-nums font-medium">{money(row.result)}</td>
                <td class="py-1 text-ink-muted">{why(row)}</td>
              </tr>
            )}
          </For>
        </tbody>
      </table>
    </Show>
  );
}

/** The rule's fields: base, adjustment and its figure, and the rounding step. */
function RuleFields(props: {
  draft: RuleDraft;
  channels: readonly string[];
  isNew: boolean;
  currency: string;
  set: (patch: Partial<RuleDraft>) => void;
}) {
  const choice = (selected: boolean) =>
    `rounded-token border px-2 py-1 text-sm ${
      selected ? "border-accent bg-accent text-primary-ink" : "border-line bg-surface-raised text-ink"
    }`;
  const setRuleMode = (mode: AdjustMode) => props.set({ mode, amount: null, bps: null });
  const [amountText, setAmountText] = createSignal(
    props.draft.amount === null
      ? ""
      : `${props.draft.amount < 0 ? "-" : ""}${formatMinor(Math.abs(props.draft.amount), exponentFor(props.currency))}`,
  );
  const setRuleAmount = (typed: string) => {
    setAmountText(typed);
    const text = typed.trim().replace("−", "-");
    const negative = text.startsWith("-");
    const magnitude = parseAmount(negative || text.startsWith("+") ? text.slice(1) : text, props.currency);
    props.set({ amount: magnitude === null ? null : negative ? -magnitude : magnitude });
  };
  const [percentTyped, setPercentTyped] = createSignal(props.draft.bps === null ? "" : percentText(props.draft.bps));
  const options = (list: readonly string[]) => list.map((channel) => ({ value: channel, label: channelLabel(channel) }));
  return (
    <div class="flex flex-col gap-4">
      <div class="grid grid-cols-2 gap-4">
        <SelectField
          label={t("priceRules.channel")}
          value={props.draft.channel}
          options={options(props.channels)}
          onChange={(channel) => props.set({ channel })}
          disabled={!props.isNew}
        />
        <Show when={props.isNew}>
          <TextField
            label={t("priceRules.priceList")}
            hint={t("priceRules.priceListHint")}
            value={props.draft.priceList}
            onInput={(typed) => props.set({ priceList: typed.trim().toUpperCase() })}
            data-step="setRulePriceList"
          />
        </Show>
        <SelectField
          label={t("priceRules.base")}
          value={props.draft.base}
          options={options(SALES_CHANNELS.filter((channel) => props.draft.priceList !== "" || channel !== props.draft.channel))}
          onChange={(base) => props.set({ base })}
        />
      </div>
      <div role="radiogroup" aria-label={t("priceRules.adjust")} class="flex flex-wrap gap-1">
        <For each={ADJUST_MODES}>
          {(mode) => (
            <button
              type="button"
              role="radio"
              aria-checked={props.draft.mode === mode}
              class={choice(props.draft.mode === mode)}
              data-step="setRuleMode"
              data-step-value={mode}
              onClick={() => setRuleMode(mode)}
            >
              {t(ADJUST_MODE_LABEL[mode])}
            </button>
          )}
        </For>
      </div>
      <Show when={props.draft.mode === "PRICE_ADJUST_MODE_PLUS_AMOUNT"}>
        <TextField
          label={t("priceRules.amount")}
          hint={t("priceRules.amountHint", { currency: props.currency })}
          value={amountText()}
          onInput={setRuleAmount}
          data-step="setRuleAmount"
        />
      </Show>
      <Show when={props.draft.mode === "PRICE_ADJUST_MODE_PLUS_PERCENT"}>
        <TextField
          label={t("priceRules.percent")}
          hint={t("priceRules.percentHint")}
          value={percentTyped()}
          onInput={(typed) => {
            setPercentTyped(typed);
            props.set({ bps: bpsFromTyped(typed) });
          }}
        />
      </Show>
      <MoneyField
        label={t("priceRules.step")}
        value={props.draft.step}
        currencyCode={props.currency}
        onChange={(step) => props.set({ step: step ?? 0 })}
        placeholder="0"
      />
      <p class="-mt-2 text-sm text-ink-muted">{t("priceRules.stepHint")}</p>
    </div>
  );
}

/** The menu's rules, one row each, named as a sentence. */
function RuleList(props: {
  rules: readonly MenuPriceRule[];
  currency: string;
  busy: boolean;
  edit: (rule: MenuPriceRule) => void;
  remove: (rule: MenuPriceRule) => void;
}) {
  return (
          <Show when={props.rules.length > 0} fallback={<EmptyState title={t("priceRules.empty")} />}>
            <ul class="flex flex-col gap-2">
              <For each={props.rules}>
                {(rule) => (
                  <li
                    class="flex flex-wrap items-center justify-between gap-2 rounded-token border border-line p-2"
                    data-rule={rule.price_list_code ? `${rule.sales_channel}/${rule.price_list_code}` : rule.sales_channel}
                  >
                    <span>
                      <span class="font-medium text-ink">{ruleTarget(rule.sales_channel, rule.price_list_code ?? "")}</span>
                      {" = "}
                      <span class="text-ink">{ruleSentence(draftFromRule(rule), props.currency)}</span>
                    </span>
                    <span class="flex gap-2">
                      <Button variant="secondary" size="sm" disabled={props.busy} onClick={() => props.edit(rule)}>
                        {t("action.edit")}
                      </Button>
                      <Button variant="danger-ghost" size="sm" disabled={props.busy} onClick={() => props.remove(rule)}>
                        {t("priceRules.remove")}
                      </Button>
                    </span>
                  </li>
                )}
              </For>
            </ul>
          </Show>
  );
}

/** The drawer's body: the rule's fields, its sentence, and every item's price under it. */
function RuleEditor(props: {
  open: { draft: RuleDraft; isNew: boolean };
  channels: readonly string[];
  menuId: string;
  placements: readonly MenuPlacement[];
  currency: string;
  nameOf: (id: string) => string;
  update: (open: { draft: RuleDraft; isNew: boolean }) => void;
}) {
  // Every item's price on the channel with the draft rule saved, priced by POS Cloud through
  // `pos-core` as the operator types (#1650); the store at the top of the console supplies the tax.
  const shown = () => props.placements.slice(0, MOST_DRAFT_ITEMS);
  const quote = createDraftQuote(() =>
    storeId() === "" || props.menuId === "" || shown().length === 0
      ? null
      : {
          tenant_id: tenantId(),
          store_id: storeId(),
          menu_id: props.menuId,
          sales_channel: props.open.draft.channel as QuoteDraftsRequest["sales_channel"],
          ...(props.open.draft.priceList === "" ? {} : { price_list_code: props.open.draft.priceList }),
          menu_item_ids: shown().map((placement) => placement.menu_item_id),
          draft_price_rule: {
            sales_channel: props.open.draft.channel,
            rule: { tenant_id: tenantId(), ...bodyFromDraft(props.open.draft) },
          },
        },
  );
  const note = () =>
    storeId() === ""
      ? t("preview.chooseStore")
      : (quote.error() ?? (quote.pricing() ? t("preview.pricing") : t("priceRules.previewHint")));
  return (
    <div class="flex flex-col gap-4">
      <RuleFields
        draft={props.open.draft}
        channels={props.channels}
        isNew={props.open.isNew}
        currency={props.currency}
        set={(patch) => props.update({ ...props.open, draft: { ...props.open.draft, ...patch } })}
      />
      <p class="text-sm font-medium text-ink">{ruleSentence(props.open.draft, props.currency)}</p>
      <p class="whitespace-pre-line text-xs text-ink-muted" data-preview="note">
        {note()}
      </p>
      <Show when={props.placements.length > MOST_DRAFT_ITEMS}>
        <p class="text-xs text-ink-muted">{t("preview.firstItems", { count: MOST_DRAFT_ITEMS })}</p>
      </Show>
      <Preview rows={previewRows(shown(), props.open.draft, quote.view())} nameOf={props.nameOf} />
    </div>
  );
}

/** The tab's state and writes: the chosen menu, its rules and placements, the open drawer. */
function usePriceRules() {
  const catalogue = createAdminResource(
    async (tenant) => {
      const [menus, items] = await Promise.all([api.listMenus(tenant), api.listItems(tenant)]);
      return { menus: menus.filter((menu) => menu.status === "active"), items };
    },
    { scope: "tenant" },
  );
  const menus = () => catalogue.value()?.menus ?? [];
  const nameOf = (id: string) => catalogue.value()?.items.find((item) => item.menu_item_id === id)?.name ?? id;

  const [menuId, setMenuId] = createSignal("");
  const [rules, setRules] = createSignal<MenuPriceRule[] | null>(null);
  const [placements, setPlacements] = createSignal<MenuPlacement[]>([]);
  const [busy, setBusy] = createSignal(false);
  const [editing, setEditing] = createSignal<{ draft: RuleDraft; isNew: boolean } | null>(null);
  const [removing, setRemoving] = createSignal<MenuPriceRule | null>(null);
  const [lastSaved, setLastSaved] = createSignal<string | null>(null);

  const readMenu = async (menu: string) => {
    if (menu === "") {
      setRules(null);
      setPlacements([]);
      return;
    }
    try {
      const [loadedRules, loadedPlacements] = await Promise.all([
        listPriceRules(tenantId(), menu),
        api.listPlacements(tenantId(), menu),
      ]);
      setRules(loadedRules);
      setPlacements(loadedPlacements);
    } catch (caught) {
      toast.error(errorMessage(caught));
    }
  };
  createEffect(on(menus, (loaded) => menuId() === "" && loaded[0] !== undefined && setMenuId(loaded[0].menu_id)));
  createEffect(on(menuId, (menu) => void readMenu(menu)));

  const chain = useStartingCurrency();
  const currency = createMemo(() => placements()[0]?.prices[0]?.unit_price.currency_code ?? chain());
  const free = () =>
    SALES_CHANNELS.filter((channel) => !(rules() ?? []).some((rule) => sameKey(rule, { channel, priceList: "" })));

  const openAddRule = () => {
    const base = "SALES_CHANNEL_DINE_IN";
    const channel = free().find((candidate) => candidate !== base) ?? "SALES_CHANNEL_DELIVERY";
    setEditing({ draft: newRuleDraft(channel, base), isNew: true });
  };
  // A new channel rule takes a channel with none; a price list's rule may sit under any channel.
  const offered = (draft: RuleDraft) => (draft.priceList === "" ? free() : SALES_CHANNELS);
  const openEditRule = (rule: MenuPriceRule) => setEditing({ draft: draftFromRule(rule), isNew: false });

  const saveRule = async () => {
    const open = editing();
    if (open === null) {
      return;
    }
    const gap = ruleGap(open.draft, rules() ?? []);
    if (gap !== null) {
      toast.error(t(gap));
      return;
    }
    if (open.isNew && (rules() ?? []).some((rule) => sameKey(rule, open.draft))) {
      toast.error(t("priceRules.gap.exists"));
      return;
    }
    setBusy(true);
    try {
      await putPriceRule(tenantId(), menuId(), open.draft.channel, bodyFromDraft(open.draft));
      setLastSaved(ruleSentence(open.draft, currency()));
      setEditing(null);
      await readMenu(menuId());
    } catch (caught) {
      toast.error(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  };

  const removeRule = async () => {
    const rule = removing();
    if (rule === null) {
      return;
    }
    setBusy(true);
    try {
      await deletePriceRule(tenantId(), menuId(), rule.sales_channel, rule.price_list_code ?? undefined);
      toast.ok(t("priceRules.removed"));
      setRemoving(null);
      await readMenu(menuId());
    } catch (caught) {
      toast.error(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  };

  return {
    catalogue, menus, nameOf, menuId, setMenuId, rules, placements, busy, editing, setEditing,
    removing, setRemoving, lastSaved, currency, offered, openAddRule, openEditRule, saveRule, removeRule,
  };
}

export function PriceRules() {
  const {
    catalogue, menus, nameOf, menuId, setMenuId, rules, placements, busy, editing, setEditing,
    removing, setRemoving, lastSaved, currency, offered, openAddRule, openEditRule, saveRule, removeRule,
  } = usePriceRules();
  return (
    <div class="flex flex-col gap-6">
      <Show when={failureOf(catalogue)}>{(message) => <Banner tone="danger" message={message()} />}</Show>
      <Card
        title={t("priceRules.title")}
        actions={
          <Button disabled={busy() || menuId() === ""} data-step="openAddRule" onClick={openAddRule}>
            {t("priceRules.add")}
          </Button>
        }
      >
        <p class="mb-3 text-sm text-ink-muted">{t("priceRules.hint")}</p>
        <SelectField
          label={t("priceRules.menu")}
          value={menuId()}
          options={menus().map((menu) => ({ value: menu.menu_id, label: menu.name }))}
          onChange={setMenuId}
          placeholder={menus().length === 0 ? t("priceRules.noMenu") : undefined}
        />
        <Show when={lastSaved()}>
          {(sentence) => (
            <p class="mt-3 text-sm text-ink" role="status" data-outcome="price-rule-saved">
              {t("priceRules.saved", { rule: sentence() })}
            </p>
          )}
        </Show>
        <div class="mt-3">
          <RuleList
            rules={rules() ?? []}
            currency={currency()}
            busy={busy()}
            edit={openEditRule}
            remove={(rule) => setRemoving(rule)}
          />
        </div>
      </Card>

      <Drawer
        open={editing() !== null}
        title={
          editing()?.isNew === false
            ? ruleTarget(editing()?.draft.channel ?? "", editing()?.draft.priceList ?? "")
            : t("priceRules.add")
        }
        closeLabel={t("action.close")}
        onClose={() => setEditing(null)}
        footer={
          <>
            <Button variant="secondary" onClick={() => setEditing(null)}>
              {t("action.cancel")}
            </Button>
            <Button disabled={busy()} data-step="saveRule" onClick={() => void saveRule()}>
              {t("action.save")}
            </Button>
          </>
        }
      >
        <Show when={editing()}>
          {(open) => (
            <RuleEditor
              open={open()}
              channels={open().isNew ? offered(open().draft) : [open().draft.channel]}
              menuId={menuId()}
              placements={placements()}
              currency={currency()}
              nameOf={nameOf}
              update={setEditing}
            />
          )}
        </Show>
      </Drawer>

      <ConfirmDialog
        open={removing() !== null}
        title={t("priceRules.removeTitle", {
          channel: ruleTarget(removing()?.sales_channel ?? "", removing()?.price_list_code ?? ""),
        })}
        message={t("priceRules.removeMessage")}
        confirmLabel={t("priceRules.remove")}
        cancelLabel={t("action.cancel")}
        closeLabel={t("action.close")}
        busy={busy()}
        danger
        onConfirm={() => void removeRule()}
        onCancel={() => setRemoving(null)}
      />
    </div>
  );
}
