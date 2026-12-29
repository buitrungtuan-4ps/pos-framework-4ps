import { Show, createEffect, createSignal, on, onMount } from "solid-js";
import { useNavigate, useSearchParams } from "@solidjs/router";

import { api } from "../api/client";
import type { BillResponse, CheckResponse, CounterOrder, PaymentRequest, ReprintResponse } from "../api/schemas";
import { KeyedFor } from "../components/KeyedFor";
import { Keypad } from "../components/Keypad";
import { PendingSettle } from "../components/PendingSettle";
import { ReadFailed } from "../components/StoreData";
import { PageHeader } from "../components/ui";
import { BillRefusal } from "../components/BillRefusal";
import { BillReductions } from "../components/BillReductions";
import { DrawerOwner } from "../components/DrawerOwner";
import { BuyerFields } from "../components/BuyerFields";
import { PreBill } from "../components/PreBill";
import { useCardTerminal } from "../components/CardTerminal";
import { CashKeys } from "../components/CashKeys";
import { OtherTenders } from "../components/OtherTenders";
import { TipKeys } from "../components/TipKeys";
import { VendorBadge } from "../components/VendorBadge";
import { holdPadWhile } from "../components/ReloadOffer";
import { t } from "../i18n";
import { money } from "../lib/money";
import {
  applySettled,
  formatAmount,
  tenderAccepted,
  walkInAsks,
} from "../state/store";
import { errorMessage } from "../lib/errors";
import { takeFocus } from "../lib/take-focus";
import { printOutcomeKey } from "../lib/print";
import { can } from "../state/permissions";
import { createCounterList } from "../state/counter-list";
import { openCounterBill } from "../state/floor-writes";
import { SendFirst } from "../components/SendFirst";
import { counterKey, createSendFirst } from "../state/unsent";
import { draftWalkIn, walkInTypeName } from "../state/draft-walk-in";
import { listsBeyondBuiltIns, type OrderRecording } from "../state/order-channels";
import { OrderTypePicker } from "../components/OrderTypePicker";
import { createApprover } from "../components/ApproverFields";
import { useVoidBill } from "../components/VoidBillPanel";
import { tenderOut, usePayActs } from "../state/pay-acts";
import { createScreenRead } from "../state/screen-read";
import { invoiceLine, receiptLine } from "../state/settle-act";
import { useBuyer } from "../state/buyer";
import { usePayPad } from "../state/pay-pad";
import { createPrint } from "../state/print-writes";
import { Children } from "../../../packages/package-renderer/src/render";
import { Button } from "../../../packages/ui-kit/src/Button";
import { Screen } from "../kit/Screen";
import { ScrollRegion } from "../kit/ScrollRegion";
import { RegionsContext, type Regions } from "../../../packages/package-renderer/src/regions";
import { NO_ACTS, PackageScreen } from "../package/screen";

// A counter order's heading: the number the guest was given, and the vendor's badge on a delivery
// order (ADR-0248 decision 5).
// The order's number, after what it is ("Giao hàng · Số 1") when the till knows its type or
// channel (UX Phase 4): a delivery order read as one more counter order.
function OrderHeading(props: { order: CounterOrder }) {
  const number = () =>
    props.order.queue_number === undefined
      ? t("counter.no_queue_number")
      : t("counter.queue_number", { number: props.order.queue_number });
  return (
    <>
      <span data-outcome="counter-order-heading">
        {((type) => (type === undefined ? number() : `${type} · ${number()}`))(walkInTypeName(props.order.order_id))}
      </span>
      <VendorBadge vendor={props.order.vendor_name} />
      <Show when={props.order.price_differs === true}>
        <span class="ml-2 text-sm font-semibold text-danger" data-outcome="price-differs">
          {t("counter.price_differs")}
        </span>
      </Show>
    </>
  );
}

// One order waiting to be paid for, opened on the pad by a tap.
function OrderCard(props: { readonly order: CounterOrder; readonly charge: () => void }) {
  return (
    <li>
      <button
        type="button"
        class="min-h-touch w-full rounded-token border border-line bg-surface p-3 text-left disabled:opacity-50"
        disabled={props.order.bill_id === undefined && !can("billing.bill.open")}
        data-step="charge"
        onClick={() => props.charge()}
      >
        <span class="flex items-baseline justify-between gap-3">
          <span class="text-lg font-semibold tabular-nums">
            <OrderHeading order={props.order} />
          </span>
          <span class="text-lg font-semibold tabular-nums">{formatAmount(props.order.total_due)}</span>
        </span>
        <span class="mt-1 block text-sm text-ink-muted">
          {props.order.items.map((line) => `${line.quantity.milli / 1000} × ${line.display_name}`).join(", ")}
        </span>
        <Show when={props.order.bill_id !== undefined}>
          <span class="mt-1 block text-sm text-accent">{t("counter.resume")}</span>
        </Show>
      </button>
    </li>
  );
}

// What the settle came to: the receipt's number, the change to hand back, and a copy on request.
function CounterSettled(props: {
  readonly bill: BillResponse;
  readonly change: number;
  readonly currency: string;
  readonly next: () => void;
}) {
  // A copy of the receipt just settled, as on the table pay screen (ADR-0164): what came of the last
  // press, or null before the first.
  const [copy, setCopy] = createSignal<ReprintResponse | null>(null);
  const [error, setError] = createSignal<string | null>(null);
  const print = createPrint(setError);
  const printAgain = (billId: string) =>
    print.run("billing.receipt.reprint", () => api.reprintReceipt(billId), setCopy);

  return (
    <>
      <p ref={takeFocus} class="mt-4 text-lg font-semibold" data-outcome="settled">
        {t("pay.settled")}
      </p>
      <p class="tabular-nums">{receiptLine(props.bill)}</p>
      {/* The e-invoice issued with it, as the table's paid panel shows it (ADR-0242). */}
      <Show when={invoiceLine(props.bill)}>
        {(line) => <p class="mt-1 text-sm tabular-nums text-ink-muted" data-outcome="einvoice">{line()}</p>}
      </Show>
      {/* The change is what the cashier acts on next, so it is the largest figure (UX-15). */}
      <Show when={props.change > 0}>
        <p class="mt-3 text-sm text-ink-muted">{t("pay.change")}<span class="block text-2xl font-semibold text-ink tabular-nums" data-outcome="change-due">{formatAmount(money(props.currency, props.change))}</span></p>
      </Show>
      <Show when={props.bill.drawer_open === "DRAWER_UNAVAILABLE"}>
        <p class="mt-1 text-sm text-danger" role="status" data-outcome="drawer-unavailable">
          {t("pay.drawer_unavailable")}
        </p>
      </Show>
      <Show when={can("billing.receipt.reprint")}>
      <Button
        class="mt-3 w-full"
        data-step="printAgain"
        disabled={print.printing()}
        onClick={() => void printAgain(props.bill.bill_id)}
      >
        {t(print.printing() ? "common.sending" : "pay.print_again")}
      </Button>
      </Show>
      <Show when={copy()}>
        {(printed) => (
          <p
            class="mt-1 text-sm text-ink-muted"
            role="status"
            data-outcome="receipt-reprinted"
          >
            {t(printOutcomeKey(printed().receipt_print, "pay.copy_printed"), {
              number: printed().copy_number,
            })}
          </p>
        )}
      </Show>
      <Show when={error()}>
        {(message) => (
          <p
            class="mt-3 rounded-token border border-danger px-3 py-2 text-danger"
            role="alert"
          >
            {message()}
          </p>
        )}
      </Show>
      <Button class="mt-4 w-full" onClick={() => props.next()}>
        {t("counter.next")}
      </Button>
    </>
  );
}

// One order's pay pad: its tip, tenders and money off, and then what its settle came to. Mounted for
// its order, so nothing chosen for one guest reaches the next.
function CounterPad(props: {
  readonly order: CounterOrder;
  /** Back to the list, saying so where the bill was voided. */
  readonly back: (voided?: boolean) => void;
}) {
  const [done, setDone] = createSignal<BillResponse | null>(null);
  const [givenChange, setGivenChange] = createSignal(0);
  const [error, setError] = createSignal<string | null>(null);

  // The order's bill, read once it is open: what it owes, and the check last printed for it. Every
  // tender waits for it, as the table's do, so an order changed since the list was read is not
  // charged at its old total.
  const billId = () => props.order.bill_id ?? null;
  const [check, setCheck] = createSignal<CheckResponse | null>(null);
  const billRead = createScreenRead(() => api.billCheck(billId() ?? ""), setCheck);
  createEffect(on(billId, (id) => id !== null && void billRead.run()));

  // The amount owed, from the edge's own figure — the same `billing::assemble` the settle proves
  // against, so the number read to the customer and the number charged are one calculation. The
  // list's figure shows until the bill's lands.
  const owed = () => check()?.total_due ?? props.order.total_due;
  const total = () => owed().amount_minor;
  const currency = () => props.order.total_due.currency_code;
  // The tip and what the guest hands over: the table pay screen's own pad (`../state/pay-pad`), over
  // the whole order, since a walk-in's bill is not split.
  const pad = usePayPad({ total, due: total, currency });
  const { tender, typing, typedText, tip } = pad;

  // The table's own money acts (ADR-0196, ADR-0204, ADR-0354, `../state/pay-acts`): a settle with no
  // answer stays pending and is asked for again under its key, never called failed.
  const acts = usePayActs({
    billId,
    onSettled: (bill, change) => (setGivenChange(change), setDone(bill)),
    onVoided: () => props.back(true),
    onTaken: () => undefined,
  });
  onMount(() => acts.resume());
  const approver = createApprover();
  const voiding = useVoidBill({ billId, approver, report: setError, voidWith: acts.voidBill });
  // A settle on its way keeps the pad, its tender saying so; one that went unanswered replaces it.
  const lookingUp = () => {
    const out = acts.pending();
    return out !== null && out.act === "settle" && out.phase !== "sending" ? out : null;
  };
  // The company asking for a tax invoice, as at a table: held for this order's settle alone.
  const buyer = useBuyer();
  const pay = (payment: PaymentRequest) => {
    setError(null);
    acts.pay([payment], total(), buyer.request(), check()?.check_printed);
  };

  const payCash = () => pay(pad.cash());

  // Exact cash in one tap, as on the table pay screen (ADR-0321 decision 8, ADR-0336): the key for
  // exactly what is owed, the sale plus any tip, is the cash tender itself, not a choice that Take
  // cash then confirms.
  const payExactCash = (amount: number) => {
    pad.choose(amount);
    payCash();
  };

  // A card, or a transfer to the store's QR recorded once the cashier has seen it arrive (see
  // `Pay.tsx`): the exact amount either way. The card terminal, as on the table pay screen, and by hand
  // where the edge has none. Every tender waits for a card that is out, as it does for a settle.
  const card = useCardTerminal({ billId: () => billId() ?? "", currency, amount: total, tip, ways: () => null,
    onChanged: (bill) => (bill.settled ? (applySettled(bill.bill_id, bill.settled), void setDone(bill.settled)) : void billRead.run()),
    onByHand: () => pay(pad.exactly("PAYMENT_METHOD_CARD")) });
  const payQr = () => pay(pad.exactly("PAYMENT_METHOD_QR"));

  // An act or a card is out, and Back waits with the tenders; a refusal holds the tenders alone.
  const waiting = () => acts.pending() !== null || card.busy();
  const held = () => check() === null || waiting() || acts.busy() !== null;

  return (
    <>
      {/* Held while a settle is out: its answer belongs to this order, not to the next one opened. */}
      <Button disabled={waiting()} onClick={() => props.back()}>{t("counter.back")}</Button>

      <Show
        when={done()}
        fallback={
          <Show when={lookingUp() === null} fallback={<PendingSettle phase={lookingUp()?.phase ?? "checking"} amount={formatAmount(owed())} onLeave={() => props.back()} />}>
            <p class="mt-4 text-sm text-ink-muted">
              <OrderHeading order={props.order} />
            </p>
            <p class="text-2xl font-semibold tabular-nums" data-outcome="counter-total">{formatAmount(owed())}</p>

            <ReadFailed read={billRead} />
            <Show when={error()}>
              {(message) => (
                <p
                  class="mt-3 rounded-token border border-danger px-3 py-2 text-danger"
                  role="alert"
                >
                  {message()}
                </p>
              )}
            </Show>
            <BillRefusal billId={billId()} message={voiding.open() ? null : acts.refusal()} onDismiss={acts.dismiss} onRetaxed={setCheck} />

            <PreBill billId={billId()} check={check()} report={setError} onPrinted={() => void billRead.run()} />

            {/* The tip and the tenders are taking payment (ADR-0158). */}
            <Show when={can("billing.payment.take")}>
            {/* The table pay screen's own tip row: the store's percentage on each key and the
                amount it adds as its second line. With no key left to offer the row is not
                drawn, since a lone "No tip" would offer nothing. */}
            <TipKeys ways={null} tip={tip()} keys={pad.tipKeys()} currency={currency()} setTip={pad.setTip} />
            <BuyerFields buyer={buyer} />

            {/* Another person's drawer takes an approver, which the settle carries (ADR-0167 decision 9). */}
            <DrawerOwner own approver />
            <Show when={tenderAccepted("PAYMENT_METHOD_CASH")}>
            <h2 class="mt-6 mb-2 text-sm font-semibold text-ink-muted">{t("pay.cash")}</h2>
            {/* The table pay screen's own cash keys: Exact takes the sale plus any tip in one
                tap (ADR-0336), a note key chooses for Take cash, and every key waits for the
                order's bill to be open on the edge. */}
            <CashKeys amounts={pad.quickCash()} due={total() + tip()} currency={currency()} tender={tender()} typing={typing()}
              waiting={check() === null} busy={held()} setTender={pad.choose} payExact={payExactCash} typeTender={pad.typeTender} />
            <Show when={typing()}>
              <p class="mt-3 text-sm text-ink-muted">{t("pay.tendered")}</p>
              <p class="text-2xl font-semibold tabular-nums" data-outcome="typed-tender">
                {pad.typedTender() === null
                  ? "—"
                  : formatAmount(money(currency(), pad.typedTender() ?? 0))}
              </p>
              <Keypad value={typedText()} onChange={pad.setTypedText} data-step="tenderKeypad" />
              <Show when={pad.shortBy()}>
                {(gap) => (
                  <p class="mt-2 text-sm text-danger" role="status">
                    {t("pay.short_by", { amount: formatAmount(money(currency(), gap())) })}
                  </p>
                )}
              </Show>
            </Show>
            <p class="mt-2 text-sm text-ink-muted">
              {t("pay.change")}:{" "}
              <span class="tabular-nums">{formatAmount(money(currency(), pad.change()))}</span>
            </p>
            </Show>

            <div class="mt-4 flex flex-col gap-2">
              <Show when={tenderAccepted("PAYMENT_METHOD_CASH")}>
                <Button kind="primary" height="money" disabled={held() || pad.invalid()} busy={waiting()} data-step="payCash" onClick={() => payCash()}>
                  {t("pay.take_cash")}
                </Button>
              </Show>
              <OtherTenders card={card} waiting={check() === null} busy={tenderOut(acts, card)} payCard={() => void card.take()} payQr={payQr} />
            </div>
            </Show>
            {/* Money off and the void, as on the table's pay screen (UX-10). A voided bill
                leaves the order open to charge again, so the pad goes back to the list. */}
            <BillReductions billId={billId} currency={currency} report={setError} onApplied={setCheck} acts={acts} voiding={voiding} approver={approver} onLeave={() => props.back()} />
          </Show>
        }
      >
        {(settled) => (
          <CounterSettled bill={settled()} change={givenChange()} currency={currency()} next={() => props.back()} />
        )}
      </Show>
    </>
  );
}

// The counter screen: the takeaway orders waiting to be paid for, and the pad that charges one
// (ADR-0093).
//
// This is the counter's floor plan. A relayed marketplace order, a public-API order or a QR counter
// order is tableless by design (ADR-0064), so it appears on no floor plan and there is no table to
// tap. Before this screen a store could accept, price, queue and fire such an order and had no way
// to take money for it — the routes existed but nothing an operator could touch reached them.
//
// The queue number is the heading of each card because it is what staff shouted at the customer and
// what the customer will say back. The order's ULID is never shown: an operator cannot read one, and
// the list is what turns the id into something tappable.
export function Takeaway() {
  const [chosen, setChosen] = createSignal<CounterOrder | null>(null);
  const [error, setError] = createSignal<string | null>(null);
  const navigate = useNavigate();
  const sendFirst = createSendFirst();
  // `?charge=<order>` is how the order screen hands a walk-in over to be paid (ADR-0146): the list
  // loads, and that order's pad opens as if its card had been tapped.
  const [search, setSearch] = useSearchParams<{ charge?: string }>();

  const explain = (caught: unknown) => setError(errorMessage(caught));

  // The counter list, read again as orders move (`../state/counter-list`), and its failure in place.
  const { orders, read: listRead } = createCounterList(
    () => chosen() === null,
    (waiting) => {
      const wanted = search.charge;
      if (wanted !== undefined) {
        setSearch({ charge: undefined });
        const order = waiting.find((candidate) => candidate.order_id === wanted);
        if (order !== undefined) {
          void charge(order);
        }
      }
    },
  );
  const refresh = () => listRead.run();

  // A walk-in guest (ADR-0146, finding F12): the counter goes straight to a new order. Before this,
  // a store without tables could charge an order someone else started and could not start one. The
  // order is opened on the edge by its first item (`../state/draft-walk-in`), so a guest who leaves
  // before ordering leaves no empty order behind.
  const openWalkIn = (channel?: string, recording?: OrderRecording) =>
    navigate(draftWalkIn(channel, recording));
  // A store that asks each walk-in guest whether they eat in or take away (ADR-0160 decision 2):
  // New order offers the two answers, and the order opens on the channel tapped. Every other store
  // opens the order at the first tap, as before.
  const [asking, setAsking] = createSignal(false);
  // A store that lists its own order types or sources (ADR-0260) offers them here too: the type's
  // base kind sets the order's channel, and the source is the till's own unless staff pick one.
  const newOrder = () => (walkInAsks() || listsBeyondBuiltIns() ? setAsking(!asking()) : void openWalkIn());

  // An order on the pad, being charged or just paid, is a sale held: no reload offer over it.
  holdPadWhile(() => chosen() !== null);

  // Back to the list. After a void it says what came of it, since the order is there to charge again.
  const [voidedNote, setVoidedNote] = createSignal(false);
  const back = (voided = false) => {
    setVoidedNote(voided);
    setChosen(null);
    setError(null);
    void refresh();
  };

  // Open a bill on the order — or resume the one already open on it. Resuming matters: a screen that
  // reloaded mid-sale would otherwise ask for a second bill, which the edge refuses (409), and the
  // cashier would be stuck looking at an order they cannot charge.
  const charge = async (order: CounterOrder) => {
    setError(null);
    // Not for food the kitchen has not been sent (pilot U1): that is asked about first.
    if (sendFirst.ask(counterKey(order.order_id), () => void charge(order))) {
      return;
    }
    setChosen(order);
    if (order.bill_id !== undefined) {
      return;
    }
    // An answer that lands once the cashier has gone back, or on to the next order, opens no pad: it
    // would put this order under the figures and the tip of that one.
    const onPad = () => chosen()?.order_id === order.order_id;
    try {
      const bill = await openCounterBill(order.order_id, refresh);
      if (onPad()) {
        setChosen({ ...order, bill_id: bill.bill_id });
      }
    } catch (caught) {
      if (onPad()) {
        explain(caught);
        setChosen(null);
      }
    }
  };

  // The regions the default package's `counter` screen arranges (`../package/regions.tsx`).
  const regions: Regions = {
    // The mark that proves this screen rendered, which is what a counter store's home must show
    // (`docs/ui-ux.md` §3). Named for the role rather than the screen: `/counter` is this list on
    // any store, and on a store with no tables it is also `/`.
    //
    // A kit `Screen` whose body is one `ScrollRegion` (ADR-0321 decision 1, step 3.6). The pay acts
    // stay in the flow rather than an `ActionBar`: the frame and the flow are two regions of the
    // package's screen, and the bar would have to reach from one into the other.
    counter_frame: (props) => (
      <Screen>
        <ScrollRegion body>
          <section class="mx-auto max-w-xl p-4" data-outcome="counter"><Children {...props} /></section>
        </ScrollRegion>
      </Screen>
    ),
    counter_flow: () => <Show
      when={chosen()}
      fallback={
        <>
          <PageHeader title={t("counter.title")} />
          <Show when={voidedNote()}><p class="mb-3 text-sm text-ink-muted" role="status" data-outcome="bill-voided">{t("pay.void_done_hint")}</p></Show>
          <Show when={can("sales.line.add")}>
          <Button
            kind="primary"
            class="mt-3 w-full"
            aria-expanded={walkInAsks() || listsBeyondBuiltIns() ? asking() : undefined}
            data-step="newOrder"
            onClick={() => newOrder()}
          >
            {t("counter.new_order")}
          </Button>
          <Show when={listsBeyondBuiltIns() && asking()}>
            <OrderTypePicker onPick={(channel, recording) => void openWalkIn(channel, recording)} />
          </Show>
          <Show when={walkInAsks() && !listsBeyondBuiltIns() && asking()}>
            <div class="mt-2 grid grid-cols-2 gap-2">
              <Button height="money" data-step="eatIn" onClick={() => void openWalkIn("SALES_CHANNEL_DINE_IN")}>
                {t("counter.eat_in")}
              </Button>
              <Button height="money" data-step="takeAway" onClick={() => void openWalkIn("SALES_CHANNEL_TAKEAWAY")}>
                {t("counter.take_away")}
              </Button>
            </div>
          </Show>
          </Show>

          <Show when={error()}>
            {(message) => (
              <p class="mt-3 rounded-token border border-danger px-3 py-2 text-danger" role="alert">
                {message()}
              </p>
            )}
          </Show>
          <SendFirst gate={sendFirst} />
          <ReadFailed read={listRead} />

          <Show
            when={(orders()?.length ?? 0) > 0}
            fallback={
              <Show when={orders() !== null}>
                <p class="mt-6 text-ink-muted">{t("counter.empty")}</p>
                <p class="mt-1 text-sm text-ink-muted">{t("counter.empty_hint")}</p>
              </Show>
            }
          >
            <ul class="mt-4 flex list-none flex-col gap-2 p-0">
              <KeyedFor each={orders() ?? []} by={(order) => order.order_id}>
                {(order) => <OrderCard order={order()} charge={() => void charge(order())} />}
              </KeyedFor>
            </ul>
          </Show>
        </>
      }
    >
      {(order) => <CounterPad order={order()} back={back} />}
    </Show>,
  };
  return <RegionsContext.Provider value={regions}><PackageScreen screenId="counter" host={NO_ACTS} /></RegionsContext.Provider>;
}
