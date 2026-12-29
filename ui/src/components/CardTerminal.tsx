// A card through the card terminal (ADR-0230): the till asks the edge, the edge asks the terminal,
// and the till shows what the terminal concluded. A decline says so and charges nothing. A result the
// terminal could not give parks the bill amber with its three exits — ask the terminal again, confirm
// it from the terminal's own slip, or cancel it on the terminal — and the card button gives way to
// them until one answers. A till that reloads reads the park back from the edge, and one that finds the
// terminal still being asked, by itself or another till, waits for it (ADR-0353). An edge with no
// terminal says so, and the card is recorded by hand as before (`onByHand`). Where the terminal was not
// reached, the card may be recorded by hand beside it, as the store's `billing.card_by_hand` lets it.

import { type Accessor, Show, createEffect, createSignal, on, onCleanup } from "solid-js";

import { ApiError, api } from "../api/client";
import type { ApproverRequest, CardResponse } from "../api/schemas";
import { t } from "../i18n";
import { errorMessage } from "../lib/errors";
import { money } from "../lib/money";
import { watchCard } from "../state/card-watch";
import { isRefusal } from "../state/money-act";
import { notingRates } from "../state/retax";
import { recheckSettle } from "../state/settle-act";
import { ApproverFields } from "./ApproverFields";

type Resolution = "LOOK_UP" | "CONFIRM" | "CANCEL";

export interface CardTerminalOptions {
  readonly billId: Accessor<string>;
  readonly currency: Accessor<string>;
  /** What the card applies to the bill, and the tip on it, in minor units. */
  readonly amount: Accessor<number>;
  readonly tip: Accessor<number>;
  readonly ways: Accessor<number | null>;
  /** The bill changed: the settled bill when the card covered it, and otherwise the bill to read again. */
  readonly onChanged: (bill: Pick<CardResponse, "bill_id" | "settled">) => void;
  /** The edge has no terminal: the card is recorded by hand. */
  readonly onByHand: () => void;
}

export interface CardTerminal {
  readonly busy: Accessor<boolean>;
  /** Whether the terminal is being asked for a card on this bill, by this till or another. */
  readonly asking: Accessor<boolean>;
  /** The attempt the bill is parked on, or null. */
  readonly parked: Accessor<string | null>;
  readonly note: Accessor<string | null>;
  readonly take: () => Promise<void>;
  readonly resolve: (action: Resolution) => void;
  /** Whether the terminal was not reached, so the card may be recorded by hand (ADR-0353 decision 10). */
  readonly byHand: Accessor<boolean>;
  readonly recordByHand: () => void;
  /** Whether a confirm or a record by hand waits for a manager's badge and PIN (ADR-0243). */
  readonly needsApprover: Accessor<boolean>;
  /** Confirms the parked card, or records one by hand, with a manager's badge and PIN. */
  readonly confirmWith: (code: string, pin: string) => void;
}

/** What became of a card this till has no answer for: whether it is still being asked for, and its end. */
function useCardWatch(
  options: CardTerminalOptions,
  held: (paymentId: string) => void,
  say: (note: string) => void,
) {
  const [asking, setAsking] = createSignal(false);
  let mounted = true;
  onCleanup(() => {
    mounted = false;
  });

  // `sent` says this till sent the card, so it owes the cashier a word whatever it reads.
  const watch = async (billId: string, sent: boolean) => {
    let seen = false;
    const fate = await watchCard(
      billId,
      () => {
        seen = true;
        setAsking(true);
      },
      () => mounted && options.billId() === billId,
    );
    if (fate === null) return;
    setAsking(false);
    if (typeof fate === "object") {
      held(fate.held);
    } else if (seen || (sent && fate === "ended")) {
      // Taken or declined while nobody here was told, or never asked for: the bill says which.
      const bill = await recheckSettle(billId).catch(() => null);
      if (bill !== null && "committed" in bill) {
        options.onChanged({ bill_id: billId, settled: bill.committed });
      } else {
        say(t(seen ? "card.ended" : "card.unanswered"));
        options.onChanged({ bill_id: billId });
      }
    } else if (sent) {
      say(t("card.unanswered"));
    }
  };
  return { asking, watch, settle: () => setAsking(false) };
}

/** Records the card by hand, as any payment is: a store that asks for a manager answers with that. */
async function takeByHand(options: CardTerminalOptions, approver?: ApproverRequest): Promise<CardResponse> {
  const of = (minor: number) => money(options.currency(), minor);
  const [billId, amount, tip] = [options.billId(), options.amount(), options.tip()];
  const taken = await notingRates(
    billId,
    api.takePayment(billId, {
      payment: { method: "PAYMENT_METHOD_CARD", tendered: of(amount + tip), applied_to_bill: of(amount), tip: of(tip) },
      split_ways: options.ways() ?? undefined,
      ...approver,
    }),
  );
  return { ...taken, payment_id: "", outcome: "PAYMENT_OUTCOME_CAPTURED" };
}

/** The card terminal's half of a pay screen: taking a card, and the park it may leave. */
export function useCardTerminal(options: CardTerminalOptions): CardTerminal {
  const [busy, setBusy] = createSignal(false);
  const [parked, setParked] = createSignal<string | null>(null);
  const [note, setNote] = createSignal<string | null>(null);
  const [needsApprover, setNeedsApprover] = createSignal(false);
  const [byHand, setByHand] = createSignal(false);
  const { asking, watch, settle } = useCardWatch(options, setParked, setNote);

  // The park is the edge's: read it whenever the bill on screen changes, so a reload shows it.
  createEffect(
    on(options.billId, (billId) => {
      setParked(null);
      setNote(null);
      setNeedsApprover(false);
      setByHand(false);
      settle();
      if (billId !== "") {
        void watch(billId, false);
      }
    }),
  );

  const answered = (answer: CardResponse) => {
    setNeedsApprover(false);
    setByHand(false);
    if (answer.outcome === "PAYMENT_OUTCOME_CAPTURED") {
      setParked(null);
      options.onChanged(answer);
    } else if (answer.outcome === "PAYMENT_OUTCOME_DECLINED") {
      setParked(null);
      setNote(t("card.declined"));
    } else {
      setNote(parked() === answer.payment_id ? t("card.still_unknown") : null);
      setParked(answer.payment_id);
    }
  };

  // An act that went unanswered may have reached the terminal: read the park back rather than guess.
  const failed = async (caught: unknown) => {
    // A 5xx that names the terminal is the edge's answer about it; one that does not, and a `408`, are not.
    if (isRefusal(caught) || (caught instanceof ApiError && caught.reason?.startsWith("CARD_"))) {
      if (caught.reason === "CARD_TERMINAL_NONE") {
        options.onByHand();
      } else if (caught.reason === "APPROVAL_REQUIRED") {
        // The store asks a manager to agree before a card is confirmed by hand (ADR-0243).
        setNeedsApprover(true);
        setNote(t("card.confirm_needs_manager"));
      } else if (caught.reason !== "BILL_RATES_CHANGED") {
        // Changed rates are the pay screen's own prompt (`BillRefusal`).
        setNote(errorMessage(caught));
        setByHand(caught.reason === "CARD_TERMINAL_UNAVAILABLE");
        setNeedsApprover(needsApprover() && caught.reason !== "CARD_BY_HAND_REFUSED");
      }
      return;
    }
    await watch(options.billId(), true);
  };

  const run = async (act: () => Promise<CardResponse>) => {
    setBusy(true);
    setNote(null);
    try {
      answered(await act());
    } catch (caught) {
      await failed(caught);
    } finally {
      setBusy(false);
    }
  };

  const take = () =>
    run(() =>
      notingRates(
        options.billId(),
        api.takeCard(options.billId(), {
          amount: money(options.currency(), options.amount()),
          tip: money(options.currency(), options.tip()),
          split_ways: options.ways() ?? undefined,
        }),
      ),
    );

  const resolve = (action: Resolution) => {
    const paymentId = parked();
    if (paymentId !== null) {
      void run(() => api.resolveCard(options.billId(), paymentId, { action }));
    }
  };

  const recordByHand = (approver?: ApproverRequest) => void run(() => takeByHand(options, approver));

  const confirmWith = (code: string, pin: string) => {
    const paymentId = parked();
    if (paymentId === null) recordByHand({ approver_code: code, approver_pin: pin });
    if (paymentId !== null) {
      void run(() =>
        api.resolveCard(options.billId(), paymentId, {
          action: "CONFIRM",
          approver_code: code,
          approver_pin: pin,
        }),
      );
    }
  };

  return { busy: () => busy() || asking(), asking, parked, note, take, resolve, byHand, recordByHand: () => recordByHand(), needsApprover, confirmWith };
}

/** The manager's badge and PIN a confirm by hand waits for (ADR-0243). */
function ConfirmApprover(props: { readonly card: CardTerminal }) {
  const [code, setCode] = createSignal("");
  const [pin, setPin] = createSignal("");
  return (
    <div class="mt-2" data-outcome="card-confirm-approver">
      <ApproverFields
        id="card-confirm-approver"
        code={code()}
        pin={pin()}
        onCode={setCode}
        onPin={setPin}
        codeLabel={t("card.approver_code")}
        pinLabel={t("card.approver_pin")}
      />
      <button
        type="button"
        class="mt-2 min-h-touch w-full rounded-token bg-primary font-semibold text-primary-ink disabled:opacity-50"
        disabled={props.card.busy() || code() === "" || pin() === ""}
        data-step="cardConfirmApproved"
        onClick={() => props.card.confirmWith(code(), pin())}
      >
        {t("card.confirm_approved")}
      </button>
    </div>
  );
}

const EXIT = "min-h-touch rounded-token border border-line bg-surface disabled:opacity-50";

/** The parked card's three exits, and what the last card came to. */
export function CardParked(props: { readonly card: CardTerminal }) {
  return (
    <>
      <Show when={props.card.asking()}>
        <p class="rounded-token border-2 border-awaiting bg-surface p-3 font-semibold" role="status" data-outcome="card-asking">
          {t("card.asking")}
        </p>
      </Show>
      <Show when={props.card.parked() !== null}>
        <div class="rounded-token border-2 border-awaiting bg-surface p-3" role="alert" data-outcome="card-unknown">
          <p class="font-semibold">{t("card.unknown")}</p>
          <div class="mt-2 flex flex-col gap-2">
            <button type="button" class={EXIT} disabled={props.card.busy()} data-step="cardLookUp" onClick={() => props.card.resolve("LOOK_UP")}>
              {t("card.look_up")}
            </button>
            <button type="button" class={EXIT} disabled={props.card.busy()} data-step="cardConfirm" onClick={() => props.card.resolve("CONFIRM")}>
              {t("card.confirm")}
            </button>
            <button type="button" class={EXIT} disabled={props.card.busy()} data-step="cardCancel" onClick={() => props.card.resolve("CANCEL")}>
              {t("card.cancel")}
            </button>
          </div>
        </div>
      </Show>
      <Show when={props.card.byHand()}>
        <button type="button" class={EXIT} disabled={props.card.busy()} data-step="cardByHand" onClick={() => props.card.recordByHand()}>
          {t("card.by_hand")}
        </button>
      </Show>
      <Show when={props.card.needsApprover()}>
        <ConfirmApprover card={props.card} />
      </Show>
      <Show when={props.card.note()}>
        {(text) => (
          <p class="text-sm text-danger" role="status" data-outcome="card-note">
            {text()}
          </p>
        )}
      </Show>
    </>
  );
}
