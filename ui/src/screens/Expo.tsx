import { Show, createEffect, createMemo } from "solid-js";

import { t } from "../i18n";
import { useDarkTakeover } from "../lib/screen";
import { can } from "../state/permissions";
import { createBumper } from "../state/kitchen-writes";
import { WriteRefused } from "../components/WriteRefused";
import {
  firedLines,
  type KitchenLine,
} from "../state/store";
import { queueNumberFor, refreshQueueNumbers } from "../state/queue-numbers";
import { RegionsContext, type Regions } from "../../../packages/package-renderer/src/regions";
import { NO_ACTS, PackageScreen } from "../package/screen";
import { KitFrame } from "../package/screen-frame";
import { KeyedFor } from "../components/KeyedFor";
import { TicketNote } from "../components/TicketNote";
import { formatQuantity } from "../lib/money";
import { Board } from "../kit/Board";
import { Ticket } from "../kit/Ticket";

interface TableGroup {
  orderId: string;
  // The table's published label, or "" for a counter order.
  label: string;
  lines: KitchenLine[];
}

// A counter ticket's heading: the guest's number, or the order's last four characters until the
// counter list has numbered it.
function counterLabel(orderId: string): string {
  const number = queueNumberFor(orderId);
  return number === undefined
    ? t("kds.counter_order", { ref: orderId.slice(-4) })
    : t("counter.queue_number", { number });
}

// One table's food on the pass, with "All away" for a person who may bump it.
function PassTicket(props: { group: TableGroup; runAway: (lines: KitchenLine[]) => void }) {
  return (
    <Ticket
      heading={
        <span class="text-lg font-semibold">
          {props.group.label === ""
            ? counterLabel(props.group.orderId)
            : t("common.table", { label: props.group.label })}
        </span>
      }
      foot={
        <Show when={can("sales.ticket.bump")}>
          <button
            type="button"
            class="mt-2 min-h-touch w-full rounded-token bg-primary font-semibold text-primary-ink"
            data-step="runAway"
            onClick={() => props.runAway(props.group.lines)}
          >
            {t("expo.all_away")}
          </button>
        </Show>
      }
    >
      <ul class="mt-1 flex w-full flex-col gap-1">
        <KeyedFor each={props.group.lines} by={(line) => line.orderLineId}>
          {(line) => (
            <li>
              {/* How many plates to look for, as the board says it. */}
              <span class="kds:text-kds">
                <Show when={line().quantityMilli !== 1000}>
                  <span class="tabular-nums">{formatQuantity(line().quantityMilli)}{"× "}</span>
                </Show>
                {line().name}
              </span>
              {/* The choices, on the same row and dimmed. The pass is checking a plated
                  table against what was ordered, and "Margherita" alone cannot be checked
                  against a 30cm. One row rather than the board's list, because the expeditor
                  is counting dishes and a second line per dish would halve how many fit. */}
              <Show when={line().modifiers.length > 0}>
                <span class="text-ink-muted" data-outcome="pass-modifiers">
                  {" "}
                  · {line().modifiers.join(" · ")}
                </span>
              </Show>
              <TicketNote note={line().note} lost={line().noteLost} />
            </li>
          )}
        </KeyedFor>
      </ul>
    </Ticket>
  );
}

// The pass: fired lines gathered by table, so the expeditor runs a whole table together. "All away"
// bumps the whole table's lines — the same durable `kitchen.ticket.bumped` event a KDS records (#44),
// so the pass and every kitchen screen agree the table is done rather than each holding a private
// acknowledgement. One table has one open order, so a group's lines share an order id.
export function Expo() {
  useDarkTakeover();

  // Grouped by order, which on a table is the table's one open order — and which keeps two counter
  // orders apart: they share the empty label, and grouping on it would have bumped one order's food
  // under the other's id.
  const groups = createMemo<TableGroup[]>(() => {
    const byOrder = new Map<string, TableGroup>();
    for (const line of firedLines()) {
      const group = byOrder.get(line.orderId) ?? {
        orderId: line.orderId,
        label: line.tableLabel,
        lines: [],
      };
      group.lines.push(line);
      byOrder.set(line.orderId, group);
    }
    return [...byOrder.values()].sort(
      (a, b) =>
        a.label.localeCompare(b.label, undefined, { numeric: true }) ||
        a.orderId.localeCompare(b.orderId),
    );
  });

  // A counter order is called by the guest's number, as on the kitchen board (see `Kds.tsx`).
  createEffect(() => {
    const counter = groups()
      .filter((group) => group.label === "")
      .map((group) => group.orderId);
    if (counter.some((orderId) => queueNumberFor(orderId) === undefined)) {
      void refreshQueueNumbers(counter);
    }
  });

  // The table leaves the pass on the tap; a refusal, or no answer, brings it back and says why.
  const bumper = createBumper();
  const runAway = (lines: KitchenLine[]) => {
    const [first] = lines;
    if (first !== undefined) {
      bumper.bump(first.orderId, lines.map((line) => line.orderLineId));
    }
  };

  // The regions the default package's `expo` screen arranges (`../package/regions.tsx`).
  const regions: Regions = {
    expo_tickets: () => <>
    <WriteRefused message={bumper.refused()} outcome="pass-bump-refused" />
    <Board columns={3}>
      <KeyedFor
        each={groups()}
        by={(group) => group.orderId}
        fallback={
          <p class="text-ink-muted" data-outcome="pass-clear">
            {t("expo.empty")}
          </p>
        }
      >
        {(group) => (
          <PassTicket group={group()} runAway={runAway} />
        )}
      </KeyedFor>
    </Board>
    <Show when={groups().length > 0}>
      <p class="mt-4 text-sm text-ink-muted">{t("expo.count", { count: groups().length })}</p>
    </Show>
    </>,
  };
  // On the kit's frame: the title pinned, the tickets scrolling under it.
  return <KitFrame.Provider value={true}><RegionsContext.Provider value={regions}><PackageScreen screenId="expo" host={NO_ACTS} /></RegionsContext.Provider></KitFrame.Provider>;
}
