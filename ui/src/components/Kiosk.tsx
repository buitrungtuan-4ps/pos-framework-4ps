// The kiosk's three components (ADR-0224 decision 6): `kiosk_menu`, `kiosk_cart` and `kiosk_done`.
// They read and change the kiosk's own order, and read its menu, through `state/kiosk.ts`. Function declarations, as every catalogued implementation is (`package/registry`).

import { For, Show, createEffect, createSignal, on } from "solid-js";

import type { CheckResponse } from "../api/schemas";
import { t } from "../i18n";
import { errorMessage } from "../lib/errors";
import { formatAmount } from "../state/store";
import { OptionSheet } from "./OptionSheet";
import { type Choice, preselected } from "../state/options";
import { type KioskItem, type KioskLine, canRemove, card, check, choosing, fewer, lines, more, offered, optionMenu, payByCard, pick as kioskItem, queueNumber, refusal, ring, sendToPay as kioskSend, setChoosing, startOver } from "../state/kiosk";

/** The choices a dish asks, on the till's own chooser: a size, toppings, a combo's dishes. */
function KioskChoices(props: { item: KioskItem }) {
  const [chosen, setChosen] = createSignal<Choice[]>([]);
  createEffect(on(() => props.item, (item) => setChosen(preselected(item, optionMenu()))));
  const add = () => {
    void ring(props.item, chosen());
    setChoosing(null);
  };
  return <OptionSheet item={props.item} choices={chosen()} onChoices={setChosen} menu={optionMenu()} error={null} onConfirm={add} onCancel={() => setChoosing(null)} />;
}

/** `kiosk_menu`: every item a guest may order, one tap each, and its choices where it has any. */
export function KioskMenu() {
  return (
    <div class="grid grid-cols-2 gap-3 tablet:grid-cols-3" data-outcome="kiosk-menu">
      <For each={offered()}>
        {(item) => (
          <button
            type="button"
            class="min-h-24 rounded-token border border-line bg-surface p-3 text-start"
            disabled={!item.available || item.sold_out}
            data-step="kioskItem"
            onClick={() => kioskItem(item)}
          >
            <span class="block text-lg font-semibold">{item.display_name}</span>
            <span class="block text-ink-muted">
              {item.available && !item.sold_out ? formatAmount(item.unit_price) : t("kiosk.sold_out")}
            </span>
          </button>
        )}
      </For>
      <Show when={choosing()}>{(item) => <KioskChoices item={item()} />}</Show>
    </div>
  );
}

/** What a line's guest chose, by name. */
function chosenNames(choices: readonly Choice[]): string {
  const { items } = optionMenu();
  return choices.map((choice) => {
    const name = items.get(choice.menuItemId)?.display_name ?? "";
    return choice.quantity > 1 ? t("kiosk.line", { count: choice.quantity, item: name }) : name;
  }).join(", ");
}

/** What the order comes to, as the edge answers it, and the fees and tax a dish's price did not show. */
function KioskTotal() {
  const parts = (bill: CheckResponse) =>
    [
      { name: t("order.subtotal"), amount: bill.subtotal },
      ...bill.fee_lines.map((fee) => ({ name: fee.display_name, amount: fee.amount })),
      { name: t("order.tax"), amount: bill.tax_total },
    ].filter((part) => part.amount.amount_minor !== 0);
  return (
    <Show when={check()}>
      {(bill) => (
        <div class="my-3 tabular-nums">
          <For each={parts(bill())}>
            {(part) => (
              <p class="flex justify-between text-ink-muted" data-outcome="kiosk-total-part">
                <span>{part.name}</span>
                <span>{formatAmount(part.amount)}</span>
              </p>
            )}
          </For>
          <p class="flex justify-between text-xl font-semibold" data-outcome="kiosk-total">
            <span>{t("order.total")}</span>
            <span>{formatAmount(bill().total_due)}</span>
          </p>
        </div>
      )}
    </Show>
  );
}

/** One line of the order: the dish, what was chosen for it, and one more or fewer of it. */
function KioskCartLine(props: { line: KioskLine }) {
  return (
    <div class="flex items-center justify-between gap-2 py-2" data-outcome="kiosk-line">
      <span>
        {t("kiosk.line", { count: props.line.quantity, item: props.line.item.display_name })}
        <Show when={props.line.choices.length > 0}>
          <span class="block text-sm text-ink-muted" data-outcome="kiosk-choices">{chosenNames(props.line.choices)}</span>
        </Show>
      </span>
      <span class="flex gap-2">
        <button
          type="button"
          class="min-h-touch min-w-touch rounded-token border border-line"
          aria-label={t("kiosk.fewer", { item: props.line.item.display_name })}
          disabled={props.line.quantity === 1 && !canRemove()}
          onClick={() => void fewer(props.line)}
        >
          −
        </button>
        <button
          type="button"
          class="min-h-touch min-w-touch rounded-token border border-line"
          aria-label={t("kiosk.more", { item: props.line.item.display_name })}
          onClick={() => void more(props.line)}
        >
          +
        </button>
      </span>
    </div>
  );
}

/** `kiosk_cart`: the order so far, one more or fewer of each line, and sending it to be paid. */
export function KioskCart() {
  return (
    <section class="rounded-token border border-line bg-surface p-3" data-outcome="kiosk-cart">
      <h2 class="mb-2 text-lg font-semibold">{t("kiosk.your_order")}</h2>
      <Show when={lines().length > 0} fallback={<p class="text-ink-muted">{t("kiosk.empty")}</p>}>
        <For each={lines()}>
          {(line) => <KioskCartLine line={line} />}
        </For>
      </Show>
      <KioskTotal />
      <Show when={refusal()}>{(caught) => <p role="alert" class="text-danger">{errorMessage(caught())}</p>}</Show>
      <button
        type="button"
        class="mt-3 min-h-12 w-full rounded-token bg-primary font-semibold text-primary-ink"
        disabled={lines().length === 0}
        data-step="kioskSend"
        onClick={() => void kioskSend()}
      >
        {t("kiosk.send_to_pay")}
      </button>
    </section>
  );
}

/** The card button's words, with the amount the terminal will ask for. */
function cardLabel(): string {
  const due = check()?.total_due ?? null;
  return card() === "busy" || due === null ? t("pay.paying") : t("kiosk.pay_card", { amount: formatAmount(due) });
}

/** `kiosk_done`: the number the order is called by, and a new order for the next guest. */
export function KioskDone() {
  return (
    <section class="mx-auto max-w-md p-6 text-center" data-outcome="kiosk-done">
      <p class="text-lg">{t("kiosk.your_number")}</p>
      <p class="my-4 text-6xl font-semibold tabular-nums" data-outcome="kiosk-number">
        {queueNumber() ?? ""}
      </p>
      <KioskTotal />
      <Show when={card() === "paid"} fallback={<p class="mb-6 text-ink-muted">{t(card() === "unknown" ? "kiosk.card_unknown" : "kiosk.pay_at_counter")}</p>}>
        <p class="mb-6 font-semibold" data-outcome="kiosk-paid">{t("kiosk.card_paid")}</p>
      </Show>
      {/* A card at the kiosk, through the terminal, for the whole bill (ADR-0230 decision 7). */}
      <Show when={card() === "offered" || card() === "busy" || card() === "declined"}>
        <Show when={card() === "declined"}>
          <p class="mb-2 text-danger" role="status">{t("card.declined")}</p>
        </Show>
        <button type="button" class="mb-4 min-h-12 w-full rounded-token border border-line bg-surface px-6 font-semibold disabled:opacity-50" disabled={card() === "busy"} data-step="kioskCard" onClick={() => void payByCard()}>
          {cardLabel()}
        </button>
      </Show>
      <button type="button" class="min-h-12 rounded-token bg-primary px-6 font-semibold text-primary-ink disabled:opacity-50" disabled={card() === "busy"} onClick={startOver}>
        {t("kiosk.new_order")}
      </button>
    </section>
  );
}
