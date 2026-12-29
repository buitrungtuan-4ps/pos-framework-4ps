// A money act the edge refused, or the till refused before sending it (ADR-0196 safeguard 3): the
// refusal's own sentence, in place where the act was tapped, which the operator must dismiss before
// the act's controls take a tap again. In place rather than over the screen, as `SendFirst` is:
// `docs/ui-ux.md` §1 allows nothing that covers the screen. What the operator typed stays.

import { Show } from "solid-js";

import { t } from "../i18n";
import { takeFocus } from "../lib/take-focus";
import { Button } from "../../../packages/ui-kit/src/Button";

export function RefusalPanel(props: { readonly message: string | null; readonly onDismiss: () => void }) {
  return (
    <Show when={props.message}>
      {(message) => (
        <div
          ref={takeFocus}
          class="mt-3 rounded-token border border-danger bg-surface p-3"
          role="alertdialog"
          aria-labelledby="refusal-message"
          data-outcome="money-refused"
        >
          <p id="refusal-message" class="text-danger">
            {message()}
          </p>
          <Button class="mt-3 w-full" data-step="dismissRefusal" onClick={() => props.onDismiss()}>
            {t("common.dismiss")}
          </Button>
        </div>
      )}
    </Show>
  );
}
