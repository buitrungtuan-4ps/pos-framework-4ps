// Taking money off a bill before it settles (roadmap B2.2): the act and its panel, for any screen
// that takes payment on a bill.
//
// Three taps from the order screen — pay, discount, reason — which is §6's ceiling for a rare action
// and the same shape the bill void has. The amount and the manager's badge are **typed**, and typing
// is not a tap, exactly as the shift float and the void's PIN are not.
//
// The manager is the edge's rule, not this screen's. `billing.discount.apply` is granted to a server
// and carries no PIN flag; a discount that takes the bill's discounts past the person's ceiling
// (ADR-0303, ADR-0325) needs `billing.discount.override_ceiling` and a manager. The edge sends the
// ceiling with the session (ADR-0313) and the bill's discounts so far with every bill answer, so the
// panel shows what is left — "Your limit 20,000₫ · Left on this bill 5,000₫" — before the cashier
// tries, offers to take exactly what is left instead, and, where the store enforces each person's
// own set, asks for the manager before sending an amount above it.
// The fields are offered only to a person who holds the override with approval, and the button only
// to one who holds `billing.discount.apply`, which every discount needs whatever its size.

import { For, Show, createSignal, type Accessor } from "solid-js";

import type { CheckResponse } from "../api/schemas";
import { t } from "../i18n";
import { errorMessage } from "../lib/errors";
import { aboveHeadroom } from "../lib/discount-headroom";
import { money, parsePercent } from "../lib/money";
import { useBillHeadroom } from "../state/bill-headroom";
import { asksApprover, discountCeiling, permissionsEnforced } from "../state/permissions";
import { useDiscountAct, discountRefusal } from "../state/reduction-acts";
import { type DiscountAsk, formatAmount, reasonsFor, state as store } from "../state/store";
import { Button } from "../kit/Button";
import { ReasonList, reasonChoices } from "../kit/ReasonList";
import { Sheet } from "../kit/Sheet";
import { PendingSettle } from "./PendingSettle";
import { RefusalPanel } from "./RefusalPanel";
import { ApproverFields, type Approver } from "./ApproverFields";
import { Keypad } from "./Keypad";

// The action a discount cites. Its own action, like the void's: a store may publish "Goodwill" for
// knocking money off and not for cancelling a bill, and the edge refuses a reason published for the
// wrong one — so a picker that offered both would offer a refusal.
export const DISCOUNT = "REASON_ACTION_DISCOUNT";

/** A screen's discount: whether its panel is open, what is typed, and the two taps that make it. */
export function useDiscount(options: {
  billId: Accessor<string | null>;
  currency: Accessor<string>;
  approver: Approver;
  /** The screen's error line: cleared on each tap, and given a refusal's sentence. */
  report: (message: string | null) => void;
  /** The bill as the edge re-priced it. */
  onApplied: (totals: CheckResponse) => void;
  /** What the bill comes to, where the screen knows it, for the till's own check (ADR-0196). */
  due?: Accessor<number | null>;
  /**
   * The bill's discounts so far, `manual_discount_total` in minor units, where the screen holds the
   * bill's answer (ADR-0325). Without it, the panel reads the bill as it opens.
   */
  discounted?: Accessor<number | null>;
}) {
  const [open, setOpen] = createSignal(false);
  // Whether what is typed is a percentage (ADR-0314): only where the store takes both does the
  // person choose; a store that takes one form decides it.
  const [byRate, chooseRate] = createSignal(false);
  const rateEntry = () =>
    store.discountEntry === "DISCOUNT_ENTRY_RATE" ||
    (store.discountEntry === "DISCOUNT_ENTRY_AMOUNT_AND_RATE" && byRate());
  const choosable = () => store.discountEntry === "DISCOUNT_ENTRY_AMOUNT_AND_RATE";
  // What comes off, as typed. A string, not a number, because a half-typed "1" must stay "1" rather
  // than becoming a figure the screen then reformats under the operator's fingers.
  const [text, setText] = createSignal("");

  // Minor units, or null while what has been typed is not a number the till can send. Integer the
  // whole way (ADR-0028): the field takes digits and nothing else, so there is no decimal to lose.
  const amount = () => {
    if (rateEntry()) {
      return null;
    }
    const typed = text().trim();
    if (typed === "" || !/^[0-9]+$/.test(typed)) {
      return null;
    }
    const value = Number(typed);
    return value > 0 ? value : null;
  };

  // What is sent: the amount, or the rate the edge turns into one. Null while neither is typed.
  const ask = (): DiscountAsk | null => {
    if (rateEntry()) {
      const rate = parsePercent(text());
      return rate === null ? null : { rate };
    }
    const value = amount();
    return value === null ? null : { amount: money(options.currency(), value) };
  };

  // The reason buttons stay disabled until there is an amount and a manager, for the reason the
  // void's are: a button that can only produce a refusal teaches an operator the till is unreliable.
  //
  // Where the store enforces each person's own set, a person holding the override with approval is
  // offered the manager's fields rather than made to fill them: a discount within what their ceiling
  // leaves on the bill goes through alone (ADR-0158, ADR-0325). An amount above it waits for the
  // manager before it is sent rather than being refused after; a percentage, whose amount only the
  // edge works out, and anything with no figure from the edge, are left to the edge's answer, as
  // before. One half-typed is waited for, never dropped.
  const asks = () => asksApprover("billing.discount.override_ceiling");
  const optional = () => asks() && permissionsEnforced();
  // Held to what is left on the bill, not to the ceiling alone (ADR-0325).
  const bill = useBillHeadroom({ billId: options.billId, discounted: options.discounted });
  const overLimit = () => aboveHeadroom(amount(), bill.limit());
  const ready = () =>
    ask() !== null &&
    (options.approver.typed() ||
      !asks() ||
      (optional() && !overLimit() && options.approver.code().trim() === "" && options.approver.pin() === ""));

  const closeDiscount = () => {
    setOpen(false);
    setText("");
    chooseRate(false);
    bill.closed();
    options.approver.clear();
  };

  const askDiscount = () => {
    options.report(null);
    setOpen(true);
    bill.opened();
  };

  // The second tap: apply it, citing this reason and the manager, as a money act (ADR-0196,
  // ADR-0204): pending until the edge answers, refused at once where the till can tell. The edge
  // answers with the whole re-priced bill and the screen takes that figure — it never subtracts the
  // discount itself, because the tax follows the reduced base and a second opinion about it is a
  // second price. Above the ceiling with no manager typed, the edge names the override that was
  // missing: for a person who holds it with approval, that is a manager to fetch, not a refusal.
  //
  // A refusal redraws what is left from the bill as the edge now has it. One for the missing
  // override, sent without a manager, keeps its reason, so "apply what is left instead" can send
  // the smaller amount with it (ADR-0325 decision 3).
  let sentWithout = false;
  const act = useDiscountAct(
    (totals) => {
      options.onApplied(totals);
      closeDiscount();
    },
    (caught) => {
      const forManager = caught.reason === "PERMISSION_DENIED" && sentWithout;
      bill.refused(forManager);
      return forManager && optional() ? t("error.approval_required") : errorMessage(caught);
    },
  );
  const discountReason = (reasonCodeId: string) => {
    const id = options.billId();
    const asked = ask();
    if (id === null || asked === null) {
      return;
    }
    const value = amount();
    options.report(null);
    bill.sending(reasonCodeId);
    const approver = asks() ? options.approver.approval() : undefined;
    sentWithout = approver === undefined;
    act.send(id, asked, reasonCodeId, approver, () =>
      discountRefusal({
        amount: value,
        due: options.due?.() ?? null,
        needsApprover: asks() && (!optional() || overLimit()),
        approval: approver,
      }),
    );
  };

  const pickRate = (rate: boolean) => {
    chooseRate(rate);
    setText("");
  };

  // "Apply what is left instead" (ADR-0325 decision 3), in `../state/bill-headroom`.
  const takeHeadroom = () =>
    bill.take(amount(), (left) => { act.dismiss(); chooseRate(false); setText(String(left)); }, discountReason);

  return { open, text, setText, currency: options.currency, rateEntry, choosable, pickRate, asks, optional, overLimit, ready, closeDiscount, askDiscount, discountReason, act, headroom: bill.headroom, offersInstead: () => bill.offers(amount()), takeHeadroom };
}

/**
 * The open discount, as a sheet over the pay screen (`../kit/Sheet.tsx`, migration step 3.3): the
 * amount on its keypad, the manager's fields where asked, then the store's reasons in the pinned
 * footer, and Cancel. A reason calls `onSubmit` with its id, so the discount stays at three taps;
 * `data-step` marks the reasons for the step gate. Escape and a tap on the scrim cancel.
 */
export function DiscountPanel(props: {
  state: ReturnType<typeof useDiscount>;
  approver: Approver;
  onSubmit: (reasonCodeId: string) => void;
  "data-step"?: string;
}) {
  return (
    <Sheet
      title={t("pay.discount_title")}
      onCancel={() => props.state.closeDiscount()}
      data-outcome="discount-panel"
      footer={<DiscountFooter state={props.state} onSubmit={props.onSubmit} data-step={props["data-step"]} />}
    >
      <Show when={props.state.choosable()}>
        <EntryChoice state={props.state} />
      </Show>
      <label class="mt-2 block text-sm">
        {t(props.state.rateEntry() ? "pay.discount_rate" : "pay.discount_amount")}
        <input
          id="discount-amount"
          type="text"
          inputmode={props.state.rateEntry() ? "decimal" : "numeric"}
          class="mt-1 min-h-touch w-full rounded-token border border-line bg-surface px-2 tabular-nums"
          value={props.state.text()}
          onInput={(event) => props.state.setText(event.currentTarget.value)}
        />
      </label>
      <Keypad
        value={props.state.text()}
        onChange={props.state.setText}
        mode={props.state.rateEntry() ? "percent" : "amount"}
        data-step="discountKeypad"
      />
      <DiscountRule state={props.state} />
      <HeadroomOffer state={props.state} />
      <Show when={props.state.asks()}>
        <ApproverFields
          id="discount-approver"
          code={props.approver.code()}
          pin={props.approver.pin()}
          onCode={props.approver.setCode}
          onPin={props.approver.setPin}
          codeLabel={t("pay.approver_code")}
          pinLabel={t("pay.approver_pin")}
        />
      </Show>
    </Sheet>
  );
}

/** Amount or percentage, where the store takes both (ADR-0314): the chosen one filled and checked. */
function EntryChoice(props: { state: ReturnType<typeof useDiscount> }) {
  return (
    <div class="grid grid-cols-2 gap-2" role="group" aria-label={t("pay.discount_entry")}>
      <For each={[false, true]}>
        {(rate) => (
          <button
            type="button"
            class={`inline-flex min-h-touch items-center justify-center gap-2 rounded-token border px-3 ${
              props.state.rateEntry() === rate ? "border-selected-ink bg-selected font-semibold text-selected-ink" : "border-line"
            }`}
            aria-pressed={props.state.rateEntry() === rate}
            onClick={() => props.state.pickRate(rate)}
          >
            <Show when={props.state.rateEntry() === rate}>
              <Check />
            </Show>
            {t(rate ? "pay.discount_by_rate" : "pay.discount_by_amount")}
          </button>
        )}
      </For>
    </div>
  );
}

/** The pinned footer: the reasons that send it, what came of the last one, and Cancel. */
function DiscountFooter(props: { state: ReturnType<typeof useDiscount>; onSubmit: (reasonCodeId: string) => void; "data-step"?: string }) {
  return (
    <>
      <p class="text-sm text-ink-muted">{t("pay.discount_reason")}</p>
      <ReasonList
        class="mt-2"
        label={t("pay.discount_reason")}
        reasons={reasonChoices(reasonsFor(DISCOUNT))}
        disabled={!props.state.ready() || props.state.act.phase() !== "idle" || props.state.act.refusal() !== null}
        data-step={props["data-step"]}
        onChange={(reason) => props.onSubmit(reason)}
      />
      <Show when={props.state.act.phase() !== "idle"}>
        <PendingSettle act="discount" phase={props.state.act.phase()} amount="" onLeave={() => props.state.closeDiscount()} />
      </Show>
      <RefusalPanel message={props.state.act.refusal()} onDismiss={props.state.act.dismiss} />
      <Button class="mt-3 w-full" onClick={() => props.state.closeDiscount()}>
        {t("common.cancel")}
      </Button>
    </>
  );
}

/**
 * The one sentence that says who may take this discount off. It used to be two: the person's limit
 * (ADR-0313) and, under it, whether a manager was asked — "Every discount needs a manager's
 * approval." then "A manager must approve this discount.", the same thing twice. The first that
 * applies is said:
 *
 * 1. a manager is asked for every discount (the store does not enforce each person's own set):
 *    "A manager must approve this discount.";
 * 2. the edge sent the person's limit, which bounds the sum of the bill's discounts (ADR-0325):
 *    "Your limit 20,000₫ · Left on this bill 5,000₫", or, with nothing left, that every discount
 *    on this bill needs a manager; from an edge too old to send the bill's discounts so far, the
 *    limit alone, "Your limit: 20,000₫. A manager approves more.";
 * 3. the manager is offered for a discount above a limit the edge has not sent: "A discount above
 *    your limit needs a manager's code and PIN.".
 *
 * Nothing where none applies. The rule itself is the edge's; this only words it.
 */
function DiscountRule(props: { state: ReturnType<typeof useDiscount> }) {
  const sentence = () => {
    const ceiling = discountCeiling();
    const left = props.state.headroom();
    const shown = (minor: number) => formatAmount(money(props.state.currency(), minor));
    if (props.state.asks() && !props.state.optional()) {
      return t("pay.discount_manager");
    }
    if (ceiling === null) {
      return props.state.asks() ? t("pay.discount_over_limit") : null;
    }
    if (ceiling === 0 || left === 0) {
      return t("pay.discount_limit_none");
    }
    return left === null
      ? t("pay.discount_limit", { amount: shown(ceiling) })
      : t("pay.discount_headroom", { ceiling: shown(ceiling), headroom: shown(left) });
  };
  return (
    <Show when={sentence()}>
      {(text) => (
        <p class="mt-2 text-sm text-ink-muted" data-outcome="discount-limit">
          {text()}
        </p>
      )}
    </Show>
  );
}

/**
 * "Apply 5,000₫ instead": exactly what is left on the bill, where the typed amount is more than that
 * or the edge refused it for want of a manager (ADR-0325 decision 3). Not drawn with nothing left.
 */
function HeadroomOffer(props: { state: ReturnType<typeof useDiscount> }) {
  return (
    <Show when={props.state.offersInstead() ? props.state.headroom() : null}>
      {(left) => (
        <button
          type="button"
          class="mt-2 min-h-touch w-full rounded-token border border-line px-3 text-start disabled:opacity-50"
          disabled={props.state.act.phase() !== "idle"}
          data-outcome="discount-headroom"
          onClick={() => props.state.takeHeadroom()}
        >
          {t("pay.discount_headroom_instead", { amount: formatAmount(money(props.state.currency(), left())) })}
        </button>
      )}
    </Show>
  );
}

/** The mark on the chosen entry mode, beside its label: the choice is never colour alone. */
function Check() {
  return (
    <svg class="size-4 shrink-0" viewBox="0 0 16 16" fill="none" aria-hidden="true">
      <path d="M3 8.5l3 3 7-7" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" />
    </svg>
  );
}
