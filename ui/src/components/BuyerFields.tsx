// The corporate buyer on the pay screen, when a company asks for a tax invoice (ADR-0107). Behind a
// disclosure the cashier only opens on request, so an ordinary sale costs no extra tap. The screen
// holds what is typed for the length of one settle and never stores it (`../screens/Pay.tsx`).

import { Show } from "solid-js";

import { t } from "../i18n";
import { taxCodeLooksValid } from "../state/settle-act";

export function BuyerFields(props: {
  readonly name: string;
  readonly taxCode: string;
  readonly address: string;
  readonly email: string;
  readonly setName: (value: string) => void;
  readonly setTaxCode: (value: string) => void;
  readonly setAddress: (value: string) => void;
  readonly setEmail: (value: string) => void;
}) {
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
          value={props.name}
          onInput={(event) => props.setName(event.currentTarget.value)}
        />
      </label>
      <label class="mt-2 block text-sm">
        {t("pay.buyer_tax_code")}
        <input
          type="text"
          class="mt-1 min-h-touch w-full rounded-token border border-line bg-surface px-2"
          value={props.taxCode}
          onInput={(event) => props.setTaxCode(event.currentTarget.value)}
        />
      </label>
      <Show when={!taxCodeLooksValid(props.taxCode)}>
        <p class="mt-1 text-sm text-danger" data-outcome="buyer-tax-code-shape">{t("pay.buyer_tax_code_shape")}</p>
      </Show>
      <label class="mt-2 block text-sm">
        {t("pay.buyer_address")}
        <input
          type="text"
          class="mt-1 min-h-touch w-full rounded-token border border-line bg-surface px-2"
          value={props.address}
          onInput={(event) => props.setAddress(event.currentTarget.value)}
        />
      </label>
      <label class="mt-2 block text-sm">
        {t("pay.buyer_email")}
        <input
          type="email"
          class="mt-1 min-h-touch w-full rounded-token border border-line bg-surface px-2"
          value={props.email}
          onInput={(event) => props.setEmail(event.currentTarget.value)}
        />
      </label>
    </details>
  );
}
