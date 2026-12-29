// The corporate buyer on the pay screen and the counter's pad, when a company asks for a tax invoice
// (ADR-0107). Behind a disclosure the cashier only opens on request, so an ordinary sale costs no
// extra tap. What is typed is held for the length of one settle and never stored (`../state/buyer`).

import { Show } from "solid-js";

import { t } from "../i18n";
import type { Buyer } from "../state/buyer";
import { taxCodeLooksValid } from "../state/settle-act";

export function BuyerFields(props: { readonly buyer: Buyer }) {
  return (
    <details class="mt-6 rounded-token border border-line bg-surface px-3 py-2">
      <summary class="min-h-touch content-center cursor-pointer text-sm font-semibold text-ink-muted">
        {t("pay.buyer")}
      </summary>
      <p class="mt-1 text-sm text-ink-muted">{t("pay.buyer_hint")}</p>
      <label class="mt-3 block text-sm">
        {t("pay.buyer_name")}
        <input
          type="text"
          class="mt-1 min-h-touch w-full rounded-token border border-line bg-surface px-2"
          value={props.buyer.name()}
          onInput={(event) => props.buyer.setName(event.currentTarget.value)}
        />
      </label>
      <label class="mt-2 block text-sm">
        {t("pay.buyer_tax_code")}
        <input
          type="text"
          class="mt-1 min-h-touch w-full rounded-token border border-line bg-surface px-2"
          value={props.buyer.taxCode()}
          onInput={(event) => props.buyer.setTaxCode(event.currentTarget.value)}
        />
      </label>
      <Show when={!taxCodeLooksValid(props.buyer.taxCode())}>
        <p class="mt-1 text-sm text-danger" data-outcome="buyer-tax-code-shape">{t("pay.buyer_tax_code_shape")}</p>
      </Show>
      <label class="mt-2 block text-sm">
        {t("pay.buyer_address")}
        <input
          type="text"
          class="mt-1 min-h-touch w-full rounded-token border border-line bg-surface px-2"
          value={props.buyer.address()}
          onInput={(event) => props.buyer.setAddress(event.currentTarget.value)}
        />
      </label>
      <label class="mt-2 block text-sm">
        {t("pay.buyer_email")}
        <input
          type="email"
          class="mt-1 min-h-touch w-full rounded-token border border-line bg-surface px-2"
          value={props.buyer.email()}
          onInput={(event) => props.buyer.setEmail(event.currentTarget.value)}
        />
      </label>
    </details>
  );
}
