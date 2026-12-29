// A sentence the operator must not miss, in a box: an act the edge refused, a form's error, a warning
// about the device (`docs/ui-ux.md` §2). Drawn where the act was tapped, only while there is a
// message, so the caller passes the message it holds and needs no condition of its own.
//
// It says itself to a screen reader as it appears: at once (`alert`), or, for a state that was there
// before anybody looked, when the reader is next idle (`status`).
//
// Not for money: a refused payment must be dismissed (`../components/RefusalPanel.tsx`). Pure: the
// caller passes the words.

import { Show, type JSX } from "solid-js";

export function Notice(props: {
  /** What to say; nothing is drawn while there is nothing. */
  readonly message: string | null | undefined;
  readonly role?: "alert" | "status";
  /** Placement only (`docs/ui-ux.md` §2). */
  readonly class?: string;
  readonly "data-outcome"?: string;
}): JSX.Element {
  return (
    <Show when={props.message}>
      <p class={`rounded-token border border-danger px-3 py-2 text-danger ${props.class ?? ""}`} role={props.role ?? "alert"} data-outcome={props["data-outcome"]}>
        {props.message}
      </p>
    </Show>
  );
}
