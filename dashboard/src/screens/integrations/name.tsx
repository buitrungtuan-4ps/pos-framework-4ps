// A connection's name and provider, and whether a delivery vendor can be told anything (ADR-0377
// decision 4): a connection need not say where
// its vendor is answered, and a vendor that takes no answers has no such field in its provider's form.

import { Show } from "solid-js";

import type { Connection, Provider } from "../../api/schemas";
import { t } from "../../i18n";
import { providerName } from "./connection-form";

/** The setting a delivery vendor is answered at. */
const ANSWER_URL = "answer_url";

/** Whether `row` is a delivery connection whose vendor can never hear that an order was refused. */
function cannotBeTold(row: Pick<Connection, "settings">, provider: Pick<Provider, "family"> | undefined): boolean {
  return provider?.family === "INTEGRATION_FAMILY_DELIVERY" && !row.settings[ANSWER_URL];
}

/** One connection's name cell. */
export function ConnectionName(props: { row: Connection; provider: Provider | undefined }) {
  return (
    <div>
      <div>{props.row.display_name}</div>
      <div class="text-sm text-ink-muted">{providerName(props.provider, props.row.provider_id)}</div>
      <Show when={cannotBeTold(props.row, props.provider)}>
        <div class="text-sm text-ink-muted">{t("integrations.cannotBeTold")}</div>
      </Show>
    </div>
  );
}
