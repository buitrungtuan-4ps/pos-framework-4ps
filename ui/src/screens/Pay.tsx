import { Show, createMemo, createSignal, onCleanup, onMount } from "solid-js";
import { useNavigate, useParams } from "@solidjs/router";

import { api } from "../api/client";
import { createApprover } from "../components/ApproverFields";
import { DISCOUNT, DiscountPanel, useDiscount } from "../components/DiscountPanel";
import { VOID_BILL, VoidBillPanel, useVoidBill } from "../components/VoidBillPanel";
import { BillEnded } from "../components/BillEnded";
import { useCardTerminal } from "../components/CardTerminal";
import { CompPanel } from "../components/CompPanel";
import { PendingSettle } from "../components/PendingSettle";
import { BillRefusal } from "../components/BillRefusal";
import { RefusalPanel } from "../components/RefusalPanel";
import { ObjectFields } from "../components/ObjectFields";
import { PrintedCheck } from "../components/PrintedCheck";
import { usePayActs } from "../state/pay-acts";
import { usePayPad } from "../state/pay-pad";
import { announcePaid } from "../state/paid-toast";
import { useWaiveAct, waiveRefusal } from "../state/reduction-acts";
import { DrawerOwner } from "../components/DrawerOwner";
import { BuyerFields } from "../components/BuyerFields";
import { CashKeys } from "../components/CashKeys";
import { FeeWaivePanel } from "../components/FeeWaivePanel";
import { SplitByItem, SplitPicker } from "../components/SplitByItem";
import { SplitEvenly } from "../components/SplitEvenly";
import { TipKeys } from "../components/TipKeys";
import { PayAmount } from "../components/PayAmount";
import { CashTender, TakeCash } from "../components/CashTender";
import { ActionBar } from "../kit/ActionBar";
import { PayPanes, PayScroll } from "../components/PayPanes";
import { OtherTenders } from "../components/OtherTenders";
import { PaySettled } from "../components/PaySettled";
import { PayVoided } from "../components/PayVoided";
import type {
  BillResponse,
  BuyerRequest,
  CheckResponse,
  FeeLine,
  PaymentRequest,
  ReprintResponse,
} from "../api/schemas";
import { t } from "../i18n";
import { ReadFailed, WhyNoReason } from "../components/StoreData";
import { formatQuantity, money } from "../lib/money";
import {
  linesForTable,
  openBillFor,
  openBillsFor,
  reasonsFor,
  seatsEnabled,
  tenderAccepted,
  formatAmount,
} from "../state/store";
import { endedElsewhere } from "../state/closing";
import { createBillRead } from "../state/bill-read";
import { PartPayments } from "../components/PartPayments";
import { useSplitActs } from "../state/split-acts";
import { printOutcomeKey } from "../lib/print";
import { RegionsContext, type Regions } from "../../../packages/package-renderer/src/regions";
import { NO_ACTS, PackageScreen } from "../package/screen";
import { KitFrame } from "../package/screen-frame";
import { asksApprover, can } from "../state/permissions";
import { createPrint } from "../state/print-writes";
import {
  WAIVE_FEE,
  givenBackLine,
  seatPartition,
  shareOf,
} from "../state/pay-figures";

// The pay screen: the amount owed large, a cash pad with this currency's quick-cash denominations
// and its change, an optional tip, or card for the exact amount. On settlement it shows the gapless
// receipt number and the change to hand back; the table is now the floor's to clean.
//
// # The tip is optional, and that is a budget decision as much as a design one
//
// `docs/ui-ux.md` §6 caps a cash settle at three taps and this flow already spends all three
// (pay -> note -> take). A tip pad behind a button would be a fourth *required* tap and the step
// budget would fail the build, correctly. So the tip row sits in the flow already visible: a
// cashier who takes no tip taps nothing extra, and the tip's own taps are declared as their own
// task in `ui/scripts/step-tasks.mjs`.
//
// # Cash first, in panes, over an action bar
//
// Cash comes first (step 0.2 of the UI plan): it is most of a day's settles, so its keys come before
// split and tip, which most bills never touch. On a terminal the flow is two panes
// (`../kit/SplitPane.tsx`, step 3.2): the figure, split and tip, then the tenders and their keypad.
// Below a terminal the panes dissolve into one column in the order the blocks are numbered, which
// keeps cash straight under the figure. **Take cash** is the screen's `ActionBar`, a sibling after
// the panes, so it stays at the foot of the screen however long they run.
//
// Inside the package's `pay_layout` (ADR-0337) the screen is bounded to the frame (`KitFrame`): the
// amount owed is pinned at the head on one line, each pane scrolls on its own, and Take cash is the
// last row (`../components/PayPanes.tsx`). A package that does not name it keeps one scrolling body.
//
// Every tender waits for the edge's figure, and so do the cash keys, whose "Exact" is nothing until
// the figure lands. Before it lands the amount owed reads as nothing, and a tap then would ask the
// edge to settle for nothing — which it refuses, with the guest's money already on the counter. A
// bill put on screen mid-flow (the next part of a split) starts in exactly that state, so the
// window is not only the first load's.

export function Pay() {
  const params = useParams<{ id: string }>();
  const navigate = useNavigate();
  const [billId, setBillId] = createSignal<string | null>(openBillFor(params.id) ?? null);
  const [error, setError] = createSignal<string | null>(null);
  // Splitting the bill evenly between guests who each pay their own share (ADR-0220). `ways` is how
  // many shares; each share but the last is a payment the edge records as it is taken, and the last
  // settles, so what is paid is the bill's read on every till, after a reload too, never this tab's.
  const [ways, setWays] = createSignal<number | null>(null);
  // The change owed on the share just taken, shown with the shares until the next.
  const [shareChange, setShareChange] = createSignal(0);
  // The change handed back on the settle that closed the bill, summed over its payments, for the
  // settled panel: one payment's change, or what a split's cash shares were owed between them.
  const [givenChange, setGivenChange] = createSignal(0);
  const [done, setDone] = createSignal<BillResponse | null>(null);
  // The corporate buyer, when a company asks for a tax invoice (ADR-0107). Behind a disclosure the
  // cashier only opens on request, so an ordinary sale costs no extra tap and the step budget for
  // the cash flow is untouched. Held here for the length of one settle and never stored: the till
  // keeps no customer list, which is the point — a cross-bill index of buyers is a profiling
  // feature with its own consent posture, not a side effect of issuing invoices.
  const [buyerName, setBuyerName] = createSignal("");
  const [buyerTaxCode, setBuyerTaxCode] = createSignal("");
  const [buyerAddress, setBuyerAddress] = createSignal("");
  const [buyerEmail, setBuyerEmail] = createSignal("");
  // What the guest owes, as the edge assembled it (E5). Null until it arrives; the screen shows no
  // amount rather than a guess, because the till no longer has the means to guess one.
  const [check, setCheck] = createSignal<CheckResponse | null>(null);
  // The order lines the bill on screen covers, from the edge's read of that bill (ADR-0128). Null
  // until it lands, and on an edge too old to answer it: splitting by item partitions exactly these,
  // so the choice is only offered where they are known.
  const [covered, setCovered] = createSignal<readonly string[] | null>(null);
  // Splitting by item: the list of the bill's lines is open, and these are the ones picked for the
  // guest paying now. Nothing reaches the edge until the split is confirmed.
  const [picking, setPicking] = createSignal(false);
  const [picked, setPicked] = createSignal<ReadonlySet<string>>(new Set<string>());
  // Whether this bill was voided here (`../components/VoidBillPanel`). The manager's badge and PIN
  // are one pair for the void, the discount and the waive: only one of their panels is ever open,
  // and they live for the length of one refusal and are cleared with the panel.
  const [voided, setVoided] = createSignal(false);
  // What voiding a part-paid bill gave back (ADR-0220 decision 4), or null where nothing was paid.
  const [givenBack, setGivenBack] = createSignal<string | null>(null);
  const approver = createApprover();
  // The fee whose waive is being reasoned about (ADR-0159 decision 5), and the name of the last one
  // waived, which the screen says back. The manager fields are the void's and the discount's: only
  // one panel is ever open.
  const [waiving, setWaiving] = createSignal<FeeLine | null>(null);
  const [waivedFee, setWaivedFee] = createSignal<string | null>(null);

  // This bill's pre-bill, for the guest who wants to check it on paper before paying — on a split
  // table, their own part (roadmap-v3 B2.1). What came of it, or null before the first press.
  const [preBill, setPreBill] = createSignal<string | null>(null);
  // A copy of the receipt just settled, for the guest who asks for one before they leave
  // (ADR-0164): what came of the last press, or null before the first. The same act as the Today
  // screen's reprint, marked COPY and counted the same way.
  const [copy, setCopy] = createSignal<ReprintResponse | null>(null);
  const print = createPrint(setError);
  const printAgain = (id: string) =>
    print.run("billing.receipt.reprint", () => api.reprintReceipt(id), setCopy);
  const printPreBill = async () => {
    const id = billId();
    if (id === null) {
      return;
    }
    setPreBill(null);
    await print.run("billing.check.print", () => api.printBillCheck(id), (printed) => {
      setPreBill(printed.prints[0] ?? null);
      // The check read now carries it, fresh (ADR-0218), and the pay pad reads it before it pays.
      void showBill();
    });
  };

  // The bill on screen: opened where the table has none, then read (`../state/bill-read`).
  const billRead = createBillRead({
    tableId: () => params.id,
    billId,
    onOpened: (id, figure) => {
      setBillId(id);
      setCheck(figure);
    },
    onCheck: (figure, bill) => {
      setCheck(figure);
      if (bill !== null) {
        setCovered(bill.order_line_ids);
        // A split begun on another till, or before a reload, carries on where it got to.
        setWays(bill.payments?.at(-1)?.split_ways ?? ways());
      }
    },
  });
  const showBill = () => billRead.run();
  onMount(() => void showBill());

  // The edge's figure, in minor units, for the tender pad's arithmetic. Zero until the check lands,
  // which disables nothing the operator can get wrong: paying is refused without an amount owed.
  const total = () => check()?.total_due.amount_minor ?? 0;
  // The store's currency, taken from the edge's own figure rather than assumed — a store on any other
  // currency then renders and tenders correctly with no change here.
  const currency = () => check()?.total_due.currency_code ?? "";
  // The payments the edge has recorded against the bill so far, and what is left of it.
  const taken = () => check()?.payments ?? [];
  const remaining = () => check()?.remaining?.amount_minor ?? total();
  // What this payment is for: the whole bill, or in a split the next guest's share. A share is what
  // is left divided by the shares still to pay, rounded up, and the last share is whatever remains,
  // so the shares add up to the total exactly (the edge refuses anything else) and none is more than
  // one minor unit off another. Counted with a remainder, not a division rounded up (ADR-0028).
  const due = () => {
    const n = ways();
    return n === null ? total() : shareOf(remaining(), n - taken().length);
  };
  // The tip and what the guest hands over (`../state/pay-pad`), shared with the counter's pad.
  const pad = usePayPad({ total, due, currency });
  const { tender, typing, tip } = pad;

  // What the cashier typed, or nothing. A blank name means no buyer: the one field both Japan's
  // qualified invoice and India's Rule 46 require is the name, so a tax code with no name beside it
  // is an incomplete document rather than a partial one.
  const buyer = (): BuyerRequest | undefined => {
    const name = buyerName().trim();
    if (name === "") {
      return undefined;
    }
    const optional = (value: string) => (value.trim() === "" ? undefined : value.trim());
    return {
      name,
      tax_code: optional(buyerTaxCode()),
      address: optional(buyerAddress()),
      email: optional(buyerEmail()),
    };
  };

  // A bill settled here. With nothing left to say (ADR-0339) the till is back on the floor at once,
  // under its "Paid" toast; change to hand back, a split table's next part or a failed print or
  // drawer keep the settled panel, which says them. An answer that lands after the cashier has left
  // this screen moves nothing: they are somewhere else by then, and the bill is on Today's list.
  let onScreen = true;
  onCleanup(() => (onScreen = false));
  const settled = (bill: BillResponse, change = 0) => (onScreen && announcePaid(bill, change, params.id) ? navigate("/") : setDone(bill));

  // Taking payment and voiding the bill (ADR-0196, ADR-0204, `../state/pay-acts`): refused at once
  // where the till can tell, pending until the edge answers, never re-sent.
  const acts = usePayActs({
    billId,
    onSettled: (bill, change) => (setGivenChange(change), settled(bill, change)),
    onVoided: (voided) => {
      voiding.closeVoid();
      setGivenBack(givenBackLine(voided));
      setVoided(true);
    },
    onTaken: (_answer, change) => {
      setShareChange(change);
      pad.clearTender();
      void showBill();
    },
  });
  const paying = { busy: acts.busy };
  onMount(() => {
    acts.resume();
    shape.resume();
    if (billId() !== null) waiveAct.resume(billId() ?? "");
  });
  // The bill on screen settled or voided on another till; not asked while this till's own act is out.
  const ended = () => (done() === null && !voided() && paying.busy() === null ? endedElsewhere(params.id, billId()) : null);
  // Records one payment. Outside a split, or on a split's last share, that settles the bill, which
  // counts the shares already taken; before the last share the edge takes this one on its own and
  // the pad is cleared for the next guest.
  const record = (payment: PaymentRequest) => {
    const n = ways();
    setShareChange(0);
    if (n !== null && taken().length + 1 < n) {
      acts.take({ payment, ways: n, remaining: remaining(), before: taken().length }, check()?.check_printed);
      return;
    }
    acts.pay([payment], remaining(), buyer(), check()?.check_printed);
  };

  // Starts an even split. The tip row goes with it and the tip is cleared: a tip is taken on a
  // tender, and which guest's tender carries it is a question this screen does not ask yet.
  const splitEvenly = (n: number) => {
    setWays(n);
    pad.clear();
  };

  const cancelSplit = () => setWays(null);

  const payCash = () => record(pad.cash());

  // Exact cash in one tap (ADR-0321 decision 8): the key for exactly what is owed is the cash tender
  // itself, not a choice that Take cash then confirms. A mis-tap is bounded the way every settle is:
  // the act waits for the edge (ADR-0196, ADR-0204) and a settled bill is voided with approval. With a
  // tip chosen the key reads the sale plus the tip and takes that, tip and all, in the same one tap
  // (ADR-0336): one rule for the key, whatever was added before it.
  const payExact = (amount: number) => {
    pad.choose(amount);
    payCash();
  };

  // The card terminal, and the card recorded by hand where the edge has none (ADR-0230).
  const card = useCardTerminal({ billId: () => billId() ?? "", currency, amount: due, tip, ways,
    onChanged: (bill) => (bill.settled ? settled(bill.settled) : void showBill()),
    onByHand: () => cardByHand() });
  const payCard = () => void card.take();
  // A card takes the sale plus whatever tip was added: there is no note to choose and no change to
  // give, so the tendered amount is the whole of what the terminal will capture.
  const cardByHand = () => record(pad.exactly("PAYMENT_METHOD_CARD"));

  // A bank transfer to the store's QR, which the cashier records once they have seen it arrive. The
  // exact amount, like a card: the guest scans for what the bill says and there is no change to give.
  // Nothing here reaches a bank, which is why the button says the money *arrived* rather than asking
  // for it: no integration yet has a bank or gateway tell the edge a transfer landed (roadmap B10.2
  // is India's UPI equivalent).
  const payQr = () => record(pad.exactly("PAYMENT_METHOD_QR"));

  // Puts another of the table's bills on screen — the part just split off, or the next one to pay —
  // carrying nothing over from the last: its own amount, and no tender, tip, share, buyer, open
  // panel or manager's PIN from the guest before.
  const switchTo = (id: string) => {
    setCheck(null);
    setCovered(null);
    setDone(null);
    setError(null);
    setCopy(null);
    pad.clear();
    setWays(null);
    setShareChange(0);
    setGivenChange(0);
    setBuyerName("");
    setBuyerTaxCode("");
    setBuyerAddress("");
    setBuyerEmail("");
    discount.closeDiscount();
    voiding.closeVoid();
    setBillId(id);
    void showBill();
  };

  // Optimization: Memoize coveredLines and isPart using createMemo to avoid redundant O(N log N) re-filtering
  // and sorting on every access/re-render. Placed below `covered` signal to avoid TDZ errors.
  const coveredLines = createMemo(() => {
    const ids = covered();
    if (ids === null) {
      return [];
    }
    return linesForTable(params.id)
      .filter((line) => ids.includes(line.orderLineId))
      .sort((a, b) => a.orderLineId.localeCompare(b.orderLineId));
  });

  // Whether the bill on screen is a part of its table rather than all of it: it covers fewer lines
  // than the table has live ones. Then the screen says what this guest is paying for.
  const isPart = createMemo(() => {
    const ids = covered();
    const live = linesForTable(params.id).filter((line) => line.state !== "ORDER_LINE_STATE_VOIDED");
    return ids !== null && ids.length < live.length;
  });
  const partItems = () =>
    coveredLines()
      .map((line) => `${formatQuantity(line.quantityMilli)} × ${line.name}`)
      .join(", ");
  // The seat every line of the part was ordered for, when they share one: a part split off by seat
  // says whose it is.
  const partSeat = () => {
    const seats = new Set(coveredLines().map((line) => line.seat));
    const [only] = [...seats];
    return seats.size === 1 ? only : undefined;
  };

  // The bill's lines by the seat each was ordered for, seats in order and the table's own lines last:
  // the partition a split by seat proposes (ADR-0128). Null when it would not split anything — seats
  // off, or everything on one seat. A line this device does not know goes with the table's, so the
  // parts still cover exactly what the bill does, which is the one shape the edge accepts.
  const seatParts = (): string[][] | null => {
    const ids = covered();
    if (ids === null || !seatsEnabled()) {
      return null;
    }
    return seatPartition(ids, new Map(linesForTable(params.id).map((line) => [line.orderLineId, line.seat])));
  };
  // Splitting and putting back as money acts (`../state/split-acts`): the first part goes on screen
  // once the edge commits the split, and the bill is read again once it commits the merge.
  const shape = useSplitActs({
    billId,
    tableId: () => params.id,
    onSplit: ([first]) => {
      setPicking(false);
      if (first !== undefined) {
        switchTo(first);
      }
    },
    onMerged: () => {
      pad.clearTender();
      void showBill();
    },
  });
  // One tap: a bill per seat, from the seat each line already carries, and the first on screen.
  const splitBySeat = () => {
    const parts = seatParts();
    if (parts !== null) {
      setError(null);
      shape.split(covered() ?? [], parts);
    }
  };

  // Opens the bill's lines for the cashier to pick what one guest is paying for (ADR-0128).
  const splitByItem = () => {
    setError(null);
    setPicked(new Set<string>());
    setPicking(true);
  };
  const pickLine = (lineId: string) => {
    const next = new Set(picked());
    if (next.has(lineId)) {
      next.delete(lineId);
    } else {
      next.add(lineId);
    }
    setPicked(next);
  };
  // Something picked and something left. A part with nothing in it is refused by the edge, and
  // picking every line is the bill as it already is.
  const canSplitOff = () => picked().size > 0 && picked().size < (covered()?.length ?? 0);
  // Splits the picked lines off into a bill of their own and puts it on screen; the rest stay open
  // on the table as the next bill. A partition of exactly what the bill covers, which is the one
  // shape the edge accepts.
  const splitOff = () => {
    const ids = covered();
    if (ids !== null && canSplitOff()) {
      setError(null);
      shape.split(ids, [ids.filter((lineId) => picked().has(lineId)), ids.filter((lineId) => !picked().has(lineId))]);
    }
  };

  // The table's other open bills, which putting the bill back together folds into this one.
  const otherParts = () => openBillsFor(params.id).filter((id) => id !== billId());
  // Undoing a split is a merge into the bill on screen, never an edit (ADR-0128 decision 10).
  const putBack = () => {
    if (otherParts().length > 0) {
      setError(null);
      shape.merge(otherParts());
    }
  };

  // After one guest's part is paid: the next bill still open on the table.
  const nextBill = (id: string) => switchTo(id);

  // Voiding the bill and taking money off (`../components/VoidBillPanel`, `../components/DiscountPanel`).
  const voiding = useVoidBill({
    billId,
    approver,
    report: setError,
    voidWith: acts.voidBill,
  });
  const discount = useDiscount({ billId, currency, approver, report: setError, onApplied: setCheck, due: () => (check() === null ? null : total()), discounted: () => check()?.manual_discount_total?.amount_minor ?? null });

  // Waiving a fee (ADR-0159 decision 5): offered on a fee whose rule allows it, on a bill nothing
  // has been taken against yet, to a person who may waive and where the store publishes a reason to
  // cite. `billing.fee.waive` asks for an approver where the person holds it with approval, and
  // where the store does not enforce each person's own set, always.
  const waiveAsks = () => asksApprover("billing.fee.waive");
  const readyToWaive = () => !waiveAsks() || approver.typed();
  const canWaive = (fee: FeeLine) =>
    fee.waivable === true &&
    billId() !== null &&
    taken().length === 0 &&
    can("billing.fee.waive") &&
    reasonsFor(WAIVE_FEE).length > 0;

  const closeWaive = () => {
    setWaiving(null);
    approver.clear();
  };

  // The first tap opens the reasons for this fee; nothing is written until one is chosen. A
  // discount or a void half begun is put away, as the three share the manager's fields.
  const askWaiveFee = (fee: FeeLine) => {
    setError(null);
    setWaivedFee(null);
    discount.closeDiscount();
    voiding.closeVoid();
    setWaiving(fee);
  };

  // The second tap: waive it, citing this reason, as a money act (`../state/reduction-acts`). The
  // edge answers with the whole bill as it now stands and the screen takes that figure.
  let waivingName = "";
  const waiveAct = useWaiveAct((totals) => (setCheck(totals), setWaivedFee(waivingName), closeWaive()));
  const waiveFeeReason = (reasonCodeId: string) => {
    const id = billId();
    const fee = waiving();
    const approval = waiveAsks() ? approver.approval() : undefined;
    if (id !== null && fee !== null) {
      setError(null);
      waivingName = fee.display_name;
      waiveAct.send(id, fee.fee_id, reasonCodeId, approval, () => waiveRefusal({ waivable: fee.waivable, asks: waiveAsks(), approval }));
    }
  };

  // The regions the default package's `pay` screen arranges (`../package/regions.tsx`).
  const regions: Regions = {
    pay_back: () => <a
      href={`/table/${params.id}`}
      class="inline-flex min-h-touch items-center text-sm text-ink-muted no-underline"
    >
      {t("common.back_order")}
    </a>,
    pay_flow: () => <Show
      when={done()}
      fallback={
        <Show when={!voided() && ended() === null && acts.pending() === null} fallback={<PayScroll>{voided() ? <PayVoided givenBack={givenBack()} tableId={params.id} /> : acts.pending() !== null ? <PendingSettle phase={acts.pending()?.phase ?? "sending"} act={acts.pending()?.act} amount={formatAmount(money(currency(), total()))} onLeave={() => navigate("/")} /> : <BillEnded how={ended() ?? "settled"} tableId={params.id} />}</PayScroll>}>
          {/* Two panes on a terminal, one column below it, in the order the blocks are numbered. */}
          <PayPanes amount={<PayAmount part="figure" check={check()} canWaive={canWaive} waiving={waiving() !== null} askWaiveFee={askWaiveFee} />} start={<>
          <div class="order-1">
          <PayAmount check={check()} canWaive={canWaive} waiving={waiving() !== null} askWaiveFee={askWaiveFee} />
          {/* Waiving a fee (ADR-0159 decision 5), its own panel. */}
          <FeeWaivePanel
            fee={waiving()}
            asks={waiveAsks()}
            ready={readyToWaive()}
            approver={approver}
            act={waiveAct}
            waiveFeeReason={waiveFeeReason}
            closeWaive={closeWaive}
            leave={() => navigate("/")}
          />
          <Show when={waivedFee()}>
            {(name) => (
              <p class="mt-1 text-sm text-ink-muted" role="status" data-outcome="fee-waived">
                {t("pay.fee_waived", { fee: name() })}
              </p>
            )}
          </Show>
          {/*
            A part of a split table says what it is for (ADR-0128), so the guest can check it
            before paying, and the cashier is not reading out a total that matches nobody's order.
            Putting the bill back together is the way out of a split made by mistake: a merge into
            the bill on screen, which the edge records rather than edits.
          */}
          <Show when={isPart()}>
            <p class="mt-1 text-sm text-ink-muted" data-outcome="bill-part">
              {partSeat() === undefined
                ? t("pay.part_for", { items: partItems() })
                : t("pay.part_for_seat", { seat: partSeat() ?? 0, items: partItems() })}
            </p>
          </Show>
          <Show
            when={otherParts().length > 0 && taken().length === 0 && can("billing.bill.split")}
          >
            <button
              type="button"
              class="mt-2 min-h-touch w-full rounded-token border border-line text-sm text-ink-muted"
              onClick={() => putBack()}
            >
              {t("pay.put_back", { count: otherParts().length + 1 })}
            </button>
          </Show>
          {/* Before any money is taken: once a payment is against the bill, the guest has agreed
              the figure and the receipt is the paper that follows. */}
          <Show when={taken().length === 0 && can("billing.bill.open")}>
            <button
              type="button"
              class="mt-2 min-h-touch w-full rounded-token border border-line text-sm text-ink-muted disabled:opacity-50"
              disabled={billId() === null || check() === null || print.printing()}
              onClick={() => void printPreBill()}
            >
              {t(print.printing() ? "common.sending" : "order.pre_bill")}
            </button>
          </Show>
          <Show when={preBill()}>
            {(outcome) => (
              <p class="mt-1 text-sm text-ink-muted" role="status" data-outcome="bill-pre-bill-print">
                {t(printOutcomeKey(outcome(), "order.pre_bill_printed"))}
              </p>
            )}
          </Show>
          <PrintedCheck printed={check()?.check_printed} class="mt-1" />
          <ObjectFields object="DATA_OBJECT_BILL" objectId={billId() ?? undefined} />
          <BillRefusal billId={billId()} message={voiding.open() ? null : acts.refusal()} onDismiss={acts.dismiss} onRetaxed={() => void showBill()} />
          <Show when={shape.pending()}>
            {(out) => <PendingSettle act={out().act} phase={out().phase} amount="" onLeave={() => navigate("/")} />}
          </Show>
          <RefusalPanel message={shape.refusal()} onDismiss={shape.dismiss} />
          <ReadFailed read={billRead} />
          <Show when={error()}>
            {(message) => (
              <p class="mt-3 rounded-token border border-danger px-3 py-2 text-danger" role="alert">
                {message()}
              </p>
            )}
          </Show>
          </div><div class="order-3">
          {/* Splitting the bill evenly, then by item or by seat (ADR-0220, ADR-0128): each its own part. */}
          <SplitEvenly ways={ways()} takenCount={taken().length} picking={picking()} splitEvenly={splitEvenly} />
          <PartPayments check={check()} ways={ways()} due={due()} change={shareChange()} onCancel={cancelSplit} />
          <SplitByItem
            coveredCount={covered()?.length ?? null}
            picking={picking()}
            ways={ways()}
            takenCount={taken().length}
            seatParts={seatParts()}
            splitByItem={splitByItem}
            splitBySeat={splitBySeat}
          />
          <SplitPicker
            picking={picking()}
            lines={coveredLines()}
            picked={picked()}
            canSplitOff={canSplitOff()}
            pickLine={pickLine}
            splitOff={splitOff}
            setPicking={setPicking}
          />
          {/* The tip and the buyer are taking payment (ADR-0158), as the tenders are. */}
          <Show when={can("billing.payment.take")}>
          <TipKeys ways={ways()} tip={tip()} keys={pad.tipKeys()} currency={currency()} setTip={pad.setTip} />
          <BuyerFields
            name={buyerName()}
            taxCode={buyerTaxCode()}
            address={buyerAddress()}
            email={buyerEmail()}
            setName={setBuyerName}
            setTaxCode={setBuyerTaxCode}
            setAddress={setBuyerAddress}
            setEmail={setBuyerEmail}
          />
          </Show>
          </div><div class="order-5">
          {/* Giving a whole line away (ADR-0219), its own panel. */}
          <CompPanel billId={billId()} lineIds={covered() ?? []} disabled={taken().length > 0} onComped={setCheck} />
          {/* Taking money off and voiding the bill: each its own panel, shared with the counter. */}
          <Show
            when={discount.open()}
            fallback={
              <Show when={can("billing.discount.apply")}>
              <button
                type="button"
                class="mt-6 min-h-touch w-full rounded-token border border-line text-sm text-ink-muted disabled:opacity-50"
                disabled={billId() === null || reasonsFor(DISCOUNT).length === 0 || taken().length > 0}
                aria-describedby="why-discount"
                data-step="askDiscount"
                onClick={() => discount.askDiscount()}
              >
                {t("pay.discount")}
              </button>
              <Show when={taken().length > 0} fallback={<WhyNoReason action={DISCOUNT} id="why-discount" />}>
                <span id="why-discount" class="text-sm text-ink-muted" data-outcome="why-unavailable">
                  {t("pay.why_discount_taken")}
                </span>
              </Show>
              </Show>
            }
          >
            <DiscountPanel state={discount} approver={approver} data-step="discountReason" onSubmit={(id) => discount.discountReason(id)} />
          </Show>
          <Show
            when={voiding.open()}
            fallback={
              <Show when={can("billing.bill.void")}>
              <button
                type="button"
                class="mt-6 min-h-touch w-full rounded-token border border-line text-sm text-ink-muted disabled:opacity-50"
                disabled={billId() === null || reasonsFor(VOID_BILL).length === 0}
                aria-describedby="why-reasons"
                data-step="askVoidBill"
                onClick={() => voiding.askVoidBill()}
              >
                {t("pay.void")}
              </button>
              <WhyNoReason action={VOID_BILL} id="why-reasons" />
              </Show>
            }
          >
            <VoidBillPanel state={voiding} approver={approver} refusal={acts.refusal()} onDismiss={acts.dismiss} data-step="voidBillReason" onSubmit={(id) => voiding.voidBillReason(id)} />
          </Show>
          </div></>} end={<Show when={can("billing.payment.take")}>
          <div class="order-2">
          <DrawerOwner own approver />
          <Show when={tenderAccepted("PAYMENT_METHOD_CASH")}>
          <CashTender currency={currency()} typing={typing()} typedText={pad.typedText()} typed={pad.typedTender()} shortBy={pad.shortBy()} change={pad.change()} setTypedText={pad.setTypedText}>
            <CashKeys
              amounts={pad.quickCash()}
              due={due() + tip()}
              currency={currency()}
              tender={tender()}
              typing={typing()}
              waiting={check() === null}
              busy={paying.busy() !== null}
              setTender={pad.choose}
              payExact={payExact}
              typeTender={pad.typeTender}
            />
          </CashTender>
          </Show>
          </div><div class="order-4">
          <OtherTenders card={card} waiting={check() === null} busy={paying.busy()} payCard={payCard} payQr={payQr} />
          </div></Show>}
            actions={<Show when={can("billing.payment.take")}><Show when={tenderAccepted("PAYMENT_METHOD_CASH")}>
            <ActionBar class="mt-4 bg-canvas py-2"><TakeCash waiting={check() === null} invalid={pad.invalid()} busy={paying.busy()} payCash={payCash} /></ActionBar>
          </Show></Show>}
          />
        </Show>
      }
    >
      {(bill) => (
        // The settled block: what a pay flow has to reach, and what an undeclared extra tap would
        // stop it reaching (ADR-0109).
        <PayScroll><PaySettled
          bill={bill()}
          change={givenChange()}
          currency={currency()}
          tableId={params.id}
          printing={print.printing()}
          copy={copy()}
          error={error()}
          printAgain={printAgain}
          nextBill={nextBill}
        /></PayScroll>
      )}
    </Show>,
  };
  return <KitFrame.Provider value={true}><RegionsContext.Provider value={regions}><PackageScreen screenId="pay" host={NO_ACTS} /></RegionsContext.Provider></KitFrame.Provider>;
}
