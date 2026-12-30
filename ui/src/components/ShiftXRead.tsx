// The X at the till (ADR-0187 decisions 4 and 5): a read that resets nothing, for a person whose own
// role sees takings or reads an X, with its paper; and, once every drawer of the day has closed, the
// store's end of day, "All tills closed for the day", with the store's figures and their paper.
//
// The figures are the edge's. The expected cash is there only where the edge sent it: a blind-close
// store sends it only to a holder of `reports.shift.read_x`, and nothing here works it out.

import { For, Show, createEffect, createSignal, on } from "solid-js";

import { Button } from "../../../packages/ui-kit/src/Button";
import { api } from "../api/client";
import type { StoreXResponse, XFigures } from "../api/schemas";
import { t, type MessageKey } from "../i18n";
import { errorMessage } from "../lib/errors";
import { printOutcomeKey } from "../lib/print";
import { holdsOwn } from "../state/permissions";
import { formatAmount, state } from "../state/store";
import type { Money } from "../lib/money";
import {
  baseKindName,
  channelName,
  groupChannels,
  orderTypeName,
  tenderRows,
  type ChannelLine,
} from "../lib/x-channels";
import { createPrint } from "../state/print-writes";

/** Whether the person signed in reads an X: by their own role, as the edge asks. */
export function readsX(): boolean {
  return holdsOwn("reports.takings.view") || holdsOwn("reports.shift.read_x");
}

/** One figure of an X: its label and what it reads. */
type XRow = readonly [string, string];

/**
 * The X at a glance (ux-store #18, as the console's X/Z since #1485): sales, cash, card, voids and
 * discounts, and the expected cash where the edge sent it. Everything else is under **Chi tiết**.
 */
function headlineRows(figures: XFigures): readonly XRow[] {
  const voidCash = figures.voided_cash_amount;
  return [
    [t("x.sales"), formatAmount(figures.sales_amount)],
    [t("x.cash"), formatAmount(figures.tenders.cash)],
    [t("x.card"), formatAmount(figures.tenders.card)],
    [
      t("x.voids"),
      voidCash.amount_minor === 0
        ? t("x.voids_value", { count: figures.voided_bill_count })
        : t("x.voids_value_cash", { count: figures.voided_bill_count, amount: formatAmount(voidCash) }),
    ],
    [t("x.discounts"), formatAmount(figures.discount_amount)],
  ];
}

/** The rest of an X, for **Chi tiết**: a figure that moved nothing is left out. */
function detailRows(figures: XFigures): readonly XRow[] {
  const moved: (readonly [string, Money])[] = [
    ...tenderRows(figures).slice(2),
    [t("x.paid_in"), figures.paid_in_amount],
    [t("x.paid_out"), figures.paid_out_amount],
    [t("x.dropped"), figures.dropped_amount],
  ];
  return [
    [t("x.bills"), String(figures.bill_count)],
    ...moved.filter(([, amount]) => amount.amount_minor !== 0).map(([label, amount]) => [label, formatAmount(amount)] as const),
  ];
}

function Rows(props: { rows: readonly XRow[] }) {
  return (
    <For each={props.rows}>
      {([label, value]) => (
        <>
          <dt class="text-ink-muted">{label}</dt>
          <dd>{value}</dd>
        </>
      )}
    </For>
  );
}

/** The X's bills by channel and order type, each grouping under its heading (ADR-0259, ADR-0261). */
function ChannelSections(props: { figures: XFigures }) {
  const grouped = (heading: MessageKey, label: (line: ChannelLine) => string) => ({
    heading,
    rows: groupChannels(props.figures.channels, label).map(
      ([name, bills, sales]) => [`${name} (${String(bills)})`, formatAmount(sales)] as const,
    ),
  });
  const sections = () => [
    grouped(
      "x.channel_and_type",
      (line) => `${channelName(line)} · ${orderTypeName(line.order_type, line.order_type_names)}`,
    ),
    grouped("x.by_channel", channelName),
    grouped("x.by_order_type", (line) => orderTypeName(line.order_type, line.order_type_names)),
    grouped("x.by_base_kind", baseKindName),
  ];
  return (
    <For each={sections()}>
      {(section) => (
        <>
          <dt class="col-span-2 mt-2 font-semibold" data-outcome={section.heading}>
            {t(section.heading)}
          </dt>
          <Rows rows={section.rows} />
        </>
      )}
    </For>
  );
}

/** An X's figures, as the till lists them: the headline, then **Chi tiết** for the rest. */
export function XFiguresList(props: { figures: XFigures }) {
  const grid = "grid grid-cols-2 gap-x-4 gap-y-1 text-sm tabular-nums";
  return (
    <div class="mt-2" data-outcome="x-figures">
      <dl class={grid} data-outcome="x-headline">
        <Rows rows={headlineRows(props.figures)} />
        <Show when={props.figures.expected_amount}>
          {(expected) => (
            <>
              <dt class="font-semibold">{t("x.expected")}</dt>
              <dd class="font-semibold" data-outcome="x-expected">
                {formatAmount(expected())}
              </dd>
            </>
          )}
        </Show>
      </dl>
      <details class="mt-2" data-outcome="x-details">
        <summary class="inline-flex min-h-touch cursor-pointer items-center text-sm font-semibold">{t("x.details")}</summary>
        <dl class={grid}>
          <Rows rows={detailRows(props.figures)} />
          <Show when={props.figures.channels.length > 0}>
            <ChannelSections figures={props.figures} />
          </Show>
        </dl>
      </details>
    </div>
  );
}

/** Prints an X, the shift's or the store's, and says what came of it. */
function PrintX(props: { shiftId?: string }) {
  const [outcome, setOutcome] = createSignal<string | null>(null);
  const [error, setError] = createSignal<string | null>(null);
  const printer = createPrint(setError);
  const busy = printer.printing;
  const print = () =>
    printer.run("reports.shift.print_x", () => api.printX(props.shiftId), (printed) => setOutcome(printed.x_print));
  return (
    <>
      <button
        type="button"
        class="mt-3 min-h-touch w-full rounded-token border border-line font-semibold disabled:opacity-50"
        disabled={busy()}
        data-step="printX"
        onClick={() => void print()}
      >
        {t(busy() ? "common.sending" : "x.print")}
      </button>
      <Show when={outcome()}>
        {(done) => (
          <p class="mt-1 text-sm text-ink-muted" role="status" data-outcome="x-printed">
            {t(printOutcomeKey(done(), "x.printed"))}
          </p>
        )}
      </Show>
      <Show when={error()}>{(message) => <p class="mt-1 text-sm text-danger">{message()}</p>}</Show>
    </>
  );
}

/** The "X" button: this till's shift's X while it is open, else the store's. */
export function ShiftXButton() {
  const [read, setRead] = createSignal<{ figures: XFigures; shiftId?: string } | null>(null);
  const [error, setError] = createSignal<string | null>(null);
  const open = async () => {
    setError(null);
    try {
      const shift = state.shift;
      if (shift !== null && shift.state !== "SHIFT_STATE_CLOSED") {
        const x = await api.shiftX(shift.shiftId);
        setRead({ figures: x.figures, shiftId: x.shift_id });
      } else {
        const store = await api.storeX();
        setRead(store.totals === undefined ? null : { figures: store.totals });
      }
    } catch (caught) {
      setError(errorMessage(caught));
    }
  };
  return (
    <Show when={readsX()}>
      <div class="mt-4" data-outcome="x-read">
        <Show
          when={read()}
          fallback={
            <button
              type="button"
              class="min-h-touch w-full rounded-token border border-line font-semibold"
              data-step="readX"
              onClick={() => void open()}
            >
              {t("x.read")}
            </button>
          }
        >
          {(x) => (
            <div class="rounded-token border border-line bg-surface p-3">
              <h2 class="font-semibold">{t("x.title")}</h2>
              <XFiguresList figures={x().figures} />
              <PrintX shiftId={x().shiftId} />
              <Button
                kind="quiet"
                class="mt-2"
                onClick={() => setRead(null)}
              >
                {t("common.cancel")}
              </Button>
            </div>
          )}
        </Show>
        <Show when={error()}>{(message) => <p class="mt-1 text-sm text-danger">{message()}</p>}</Show>
      </div>
    </Show>
  );
}

/**
 * "All tills closed for the day", with the store's figures and their paper, once the store's X says
 * every drawer of the business date has closed. Read again whenever this till's shift or the drawer
 * list changes. Nothing for a person who reads no X.
 */
export function DayClosed() {
  const [day, setDay] = createSignal<StoreXResponse | null>(null);
  createEffect(
    on(
      () => [state.shift?.state, state.drawers] as const,
      () => {
        if (!readsX()) {
          setDay(null);
          return;
        }
        api.storeX().then(setDay, () => setDay(null));
      },
    ),
  );
  return (
    <Show when={day()?.all_closed === true && day()?.totals}>
      {(totals) => (
        <div class="mt-4 rounded-token border border-line bg-surface p-3" data-outcome="all-tills-closed">
          <p class="font-semibold">{t("x.all_closed")}</p>
          <XFiguresList figures={totals()} />
          <PrintX />
        </div>
      )}
    </Show>
  );
}
