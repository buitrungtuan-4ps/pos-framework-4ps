import { For, Show, createSignal, onCleanup, onMount } from "solid-js";

import { api } from "../api/client";
import type { RejectReason, WaitingOrder } from "../api/schemas";
import { KeyedFor } from "../components/KeyedFor";
import { ReadFailed } from "../components/StoreData";
import { t } from "../i18n";
import { TicketNote } from "../components/TicketNote";
import { parseChoices } from "../state/line-choices";
import { choiceRowsOf, formatAmount, tableLabel } from "../state/store";
import { errorMessage } from "../lib/errors";
import { isRefusal } from "../state/money-act";
import { can } from "../state/permissions";
import { createScreenRead } from "../state/screen-read";
import { confirmGuestOrder, rejectGuestOrder } from "../state/kitchen-writes";
import { RegionsContext, type Regions } from "../../../packages/package-renderer/src/regions";
import { NO_ACTS, PackageScreen } from "../package/screen";
import { KitFrame } from "../package/screen-frame";
import { Button } from "../../../packages/ui-kit/src/Button";

// The staff-confirmation queue: the guest orders waiting, and the two ways one leaves this screen
// (ADR-0116).
//
// ADR-0012 calls staff confirmation the protection on a printed QR code — a code is world-readable
// and never expires, so somebody walking past can submit to a table they are not sitting at. The
// hold that stops them was reported to the cloud and written to the store's ledger, and no screen
// ever showed it: there was nothing for a member of staff to press, and nothing on the fire path
// read it either. This screen and the fire gate are the two halves of making it real.
//
// The table is the heading of each card, because that is what a server walks to — by the label the
// floor shows, not the table's id, which read as a ULID on the card until the till review. The
// order's ULID is never shown either: an operator cannot read one.
//
// # It refreshes itself
//
// A guest's order arrives from the cloud, not from this till, so nothing on the screen would
// otherwise say a new one is waiting: the queue loaded once, when the screen opened, and an order
// placed a minute later sat unseen until somebody navigated away and back. It now reloads every
// `REFRESH_MS` while it is open, which is well inside how long a guest waits before asking a server.
const REFRESH_MS = 15_000;

// # It answers at once
//
// Confirming or refusing takes the order off the queue on the tap (ADR-0196 decision 1,
// `../state/kitchen-writes`). A refusal puts it back where it stood, with its sentence, and brings
// the reason picker back; no answer puts it back and reads the queue again, which drops it if the
// store made the act. Until the edge answers, no other order on the queue takes a tap.

/** A waiting order's heading: its delivery vendor, or the table the guest scanned (ADR-0215). */
function heading(order: { table_id: string; vendor_name?: string }): string {
  return order.vendor_name !== undefined
    ? t("confirm.vendor", { vendor: order.vendor_name })
    : t("confirm.table", { table: tableLabel(order.table_id) });
}

/**
 * A waiting order's heading, and a warning when the app's price differed from the store's menu
 * past the vendor's tolerance, so staff check it before accepting (ADR-0248 decision 1).
 */
function OrderHeading(props: { order: WaitingOrder }) {
  return (
    <>
      <h3 class="text-lg font-semibold">{heading(props.order)}</h3>
      <Show when={props.order.price_differs === true}>
        <p class="mt-1 text-sm font-semibold text-danger" data-outcome="price-differs">
          {t("confirm.price_differs")}
        </p>
      </Show>
    </>
  );
}

/** One dish the guest asked for, with its options and note: what staff agree to is the whole of it. */
function WaitingLine(props: { line: WaitingOrder["items"][number] }) {
  const choices = () => choiceRowsOf(parseChoices(props.line.modifier_choices), props.line.modifier_menu_item_ids ?? []);
  return (
    <li>
      <span class="flex items-baseline justify-between gap-3">
        <span>{props.line.display_name}</span>
        <span class="flex gap-3 tabular-nums text-ink-muted">
          <span>{`×${String(props.line.quantity.milli / 1000)}`}</span>
          <span>{formatAmount(props.line.line_total)}</span>
        </span>
      </span>
      <Show when={choices().length > 0}>
        <span class="block text-ink-muted" data-outcome="waiting-choices">
          {choices().map((row) => row.text).join(" · ")}
        </span>
      </Show>
      <TicketNote note={props.line.note} lost={props.line.note_present && props.line.note === undefined} />
    </li>
  );
}

export function Confirm() {
  const [orders, setOrders] = createSignal<WaitingOrder[] | null>(null);
  const [reasons, setReasons] = createSignal<RejectReason[]>([]);
  const [refusing, setRefusing] = createSignal<WaitingOrder | null>(null);
  const [error, setError] = createSignal<string | null>(null);
  const [busy, setBusy] = createSignal(false);

  const explain = (caught: unknown) => setError(errorMessage(caught));

  // Read every fifteen seconds, and between those with the engine's backoff after a failure. A
  // failed reload keeps what is on screen: a queue that blanked on one dropped request would be worse
  // than one that is briefly stale. Only a first load that fails shows the empty state.
  const queueRead = createScreenRead(
    () => api.awaitingConfirmation(),
    (waiting) => {
      setOrders(waiting.orders);
      setReasons(waiting.reject_reasons);
    },
    { onFailure: () => setOrders((current) => current ?? []) },
  );
  const refresh = () => queueRead.run();

  onMount(() => {
    void refresh();
    const timer = setInterval(() => void refresh(), REFRESH_MS);
    onCleanup(() => clearInterval(timer));
  });

  const list = { get: orders, set: setOrders };
  const answer = (act: Promise<void>, onRefused?: () => void) => {
    setError(null);
    setBusy(true);
    void act
      .then(() => refresh())
      .catch((caught: unknown) => {
        // A refusal brings the reason picker back; with no answer the queue's read decides.
        if (isRefusal(caught)) {
          onRefused?.();
        }
        explain(caught);
      })
      .finally(() => setBusy(false));
  };
  const confirm = (order: WaitingOrder) => answer(confirmGuestOrder(list, order.order_id, refresh));
  const askRefuse = (order: WaitingOrder) => setRefusing(order);
  const reject = (order: WaitingOrder, reason: RejectReason) => {
    setRefusing(null);
    const refused = () => setRefusing(order);
    answer(rejectGuestOrder(list, order.order_id, reason.reason_code_id, refresh), refused);
  };

  // The regions the default package's `guests` screen arranges (`../package/regions.tsx`).
  const regions: Regions = {
    confirm_queue: () => <>
    <p class="text-ink-muted">{t("confirm.subtitle")}</p>

    <Show when={error()}>
      {(message) => (
        <p class="mt-3 rounded-token border border-awaiting px-3 py-2 text-ink" role="status">
          {message()}
        </p>
      )}
    </Show>
    <ReadFailed read={queueRead} />

    <Show
      when={(orders() ?? []).length > 0}
      fallback={
        <Show when={orders() !== null}>
          <p class="mt-6 text-ink-muted" data-outcome="guests-clear">{t("confirm.empty")}</p>
        </Show>
      }
    >
      <ul class="mt-4 flex list-none flex-col gap-3 p-0">
        <KeyedFor each={orders() ?? []} by={(order) => order.order_id}>
          {(order) => (
            <li class="rounded-token border border-line bg-surface p-4" data-outcome="guest-order">
              <OrderHeading order={order()} />
              <ul class="mt-2 flex list-none flex-col gap-1 p-0 text-sm">
                <For each={order().items}>
                  {(line) => <WaitingLine line={line} />}
                </For>
              </ul>
              <p class="mt-2 text-right text-lg font-semibold tabular-nums">
                {formatAmount(order().total)}
              </p>
              <Show when={can("sales.order.confirm_qr")}>
              <div class="mt-3 grid grid-cols-2 gap-2">
                <Button kind="primary" disabled={busy()} data-step="confirm" onClick={() => confirm(order())}>
                  {t(order().confirm_fires ? "confirm.accept_and_send" : "confirm.accept")}
                </Button>
                <Button disabled={busy() || reasons().length === 0} data-step="askRefuse" onClick={() => askRefuse(order())}>
                  {t("confirm.refuse")}
                </Button>
              </div>
              </Show>
            </li>
          )}
        </KeyedFor>
      </ul>
    </Show>

    {/* The reason picker. A refusal must cite a reason from the store's managed list (ADR-0115),
        so the button that opens this is disabled when the list is empty rather than opening a
        dialog with nothing to choose. */}
    <Show when={refusing()}>
      {(order) => (
        <div class="mt-4 rounded-token border border-line bg-surface p-4">
          <h3 class="font-semibold">{t("confirm.reason_title")}</h3>
          <div class="mt-2 flex flex-col gap-2">
            <For each={reasons()}>
              {(reason) => (
                <button
                  type="button"
                  class="min-h-touch rounded-token border border-line bg-surface px-3 text-left disabled:opacity-50"
                  disabled={busy()}
                  data-step="reject"
                  onClick={() => reject(order(), reason)}
                >
                  {reason.display_name}
                </button>
              )}
            </For>
          </div>
          <Button class="mt-2 w-full" onClick={() => setRefusing(null)}>
            {t("common.cancel")}
          </Button>
        </div>
      )}
    </Show>
    </>,
  };
  // On the kit's frame (`../package/screen-frame.tsx`): the title pinned, the queue scrolling under it.
  return <KitFrame.Provider value={true}><RegionsContext.Provider value={regions}><PackageScreen screenId="guests" host={NO_ACTS} /></RegionsContext.Provider></KitFrame.Provider>;
}
