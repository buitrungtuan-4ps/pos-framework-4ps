// The tickets bumped a moment ago, each back with one tap (ADR-0364 decision 3), over the cards of a
// kitchen board and of the pass. The bump stays one tap with no question asked, and this is what makes
// a wrong one cheap.
//
// The strip keeps its place while it is empty, so a card never moves under a finger because another
// was bumped. It is one row that scrolls sideways, newest first. A store that brings nothing back
// (`kitchen.recall_seconds` 0) has no strip, nor has a person who may not bump.

import { Show, createMemo } from "solid-js";

import { t } from "../i18n";
import { moreCue } from "../lib/more-cue";
import { useStoreNow } from "../lib/store-now";
import { ticketName } from "../lib/ticket-name";
import { can } from "../state/permissions";
import { type BumpedTicket, bumpedTickets, state } from "../state/store";
import { KeyedFor } from "./KeyedFor";

/** The dishes on an entry, for a cook to know it by. */
function dishes(ticket: BumpedTicket): string {
  return ticket.lineIds.map((id) => state.lines[id]?.name ?? "").join(", ");
}

export function BumpedStrip(props: {
  /** The station whose bumps to offer, or "" for every station's. */
  readonly station: string;
  readonly recall: (ticket: BumpedTicket) => void;
}) {
  const now = useStoreNow();
  const tickets = createMemo(() => bumpedTickets(props.station, now()));
  return (
    <Show when={state.recallSeconds > 0 && can("sales.ticket.bump")}>
      <div
        ref={moreCue}
        class="mb-3 flex min-h-touch items-center gap-2 overflow-x-auto"
        role="group"
        aria-label={t("kds.just_bumped")}
        data-outcome="bumped-strip"
      >
        <KeyedFor
          each={tickets()}
          by={(ticket) => ticket.key}
          fallback={<p class="text-sm text-ink-muted">{t("kds.just_bumped_none")}</p>}
        >
          {(ticket) => (
            <button
              type="button"
              class="flex min-h-touch max-w-xs shrink-0 items-center gap-2 rounded-token border border-line bg-surface px-3 text-start text-sm"
              aria-label={t("kds.recall_ticket", {
                ticket: ticketName(ticket().orderId, ticket().tableLabel),
                dishes: dishes(ticket()),
              })}
              data-step="recall"
              onClick={() => props.recall(ticket())}
            >
              <span class="shrink-0 font-semibold">{t("kds.recall")}</span>
              <span class="shrink-0">{ticketName(ticket().orderId, ticket().tableLabel)}</span>
              <span class="truncate text-ink-muted">{dishes(ticket())}</span>
              <span class="shrink-0 tabular-nums text-ink-muted">{t("kds.recall_left", { seconds: ticket().secondsLeft })}</span>
            </button>
          )}
        </KeyedFor>
      </div>
    </Show>
  );
}
