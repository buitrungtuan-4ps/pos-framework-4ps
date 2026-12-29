// The guest's note on a kitchen ticket, on the board and on the pass: last and the loudest thing under the
// dish, because it is the part of a ticket most often about somebody's health (ADR-0157). One the edge lost
// to a restart says so in the danger colour and in words: a cook who reads nothing makes the dish as the
// menu describes it.

import { Show } from "solid-js";

import { t } from "../i18n";
import { state } from "../state/store";

export function TicketNote(props: { note: string | undefined; lost: boolean }) {
  return (
    <>
      <Show when={props.note}>
        {(text) => (
          <p class="text-base font-semibold" data-outcome="ticket-note">
            ! {text()}
          </p>
        )}
      </Show>
      <Show when={props.lost}>
        <p class="text-base font-semibold text-danger" data-outcome="ticket-note-lost">
          {t("kds.note_lost")}
        </p>
      </Show>
    </>
  );
}

// A ticket brought back after its delivery vendor was told the food was ready (ADR-0364 decision 10):
// a rider may be on the way, so it is said on the card, in words.
export function ToldReady(props: { orderId: string }) {
  return (
    <Show when={state.toldReady[props.orderId] === true}>
      <p class="text-base font-semibold text-danger" data-outcome="ticket-told-ready">
        {t("kds.told_ready")}
      </p>
    </Show>
  );
}
