// What a country's pack sets up for a new store, shown in the wizard as soon as the country is
// chosen (UX Phase 4, ux-global #2). Read from `GET /admin/countries`, never from a table in the
// console: a country's own content comes from its pack (ADR-0269), so Vietnam's e-invoice symbol
// and "MST" show for Vietnam and nowhere else, and a country added later needs no console change.

import { For, Show } from "solid-js";

import type { Country } from "../../api/schemas";
import { type MessageKey, t } from "../../i18n";
import { countryName } from "../../lib/setting-source";

/** Each receipt section a country's law may require, in the receipt editor's own words. */
const SECTION_NAME: Readonly<Record<string, MessageKey>> = {
  RECEIPT_SECTION_MODIFIERS: "settings.receipt.section.modifiers",
  RECEIPT_SECTION_PAYMENTS: "settings.receipt.section.payments",
  RECEIPT_SECTION_CHANGE_LINE: "settings.receipt.section.changeLine",
  RECEIPT_SECTION_SECOND_LANGUAGE: "settings.receipt.section.secondLanguage",
};

/** The pack's facts in words, one line each; a fact the pack does not state is left out. */
export function countryFacts(country: Country): string[] {
  const sections = country.receipt_required_sections
    .map((section) => SECTION_NAME[section])
    .filter((key): key is MessageKey => key !== undefined)
    .map((key) => t(key));
  return [
    t("wizard.packCurrency", { currency: country.currency_code }),
    t(country.prices_include_tax ? "wizard.packPricesIncluded" : "wizard.packPricesExcluded"),
    ...(country.tax_registration_label ? [t("wizard.packTaxLabel", { label: country.tax_registration_label })] : []),
    ...(country.timezone ? [t("wizard.packTimezone", { timezone: country.timezone })] : []),
    ...(sections.length > 0 ? [t("wizard.packReceipt", { sections: sections.join(", ") })] : []),
    ...(country.einvoice_symbols ? [t("wizard.packEinvoiceSymbol")] : []),
  ];
}

/** The chosen country's pack, as a short list under the country picker. Nothing before a choice. */
export function CountryFacts(props: { country: Country | undefined }) {
  return (
    <Show when={props.country}>
      {(country) => (
        <div class="rounded-token border border-line px-3 py-2 text-sm" data-testid="country-facts">
          <p class="font-medium text-ink">{t("wizard.packTitle", { country: countryName(country().code) })}</p>
          <ul class="mt-1 list-inside list-disc text-ink-muted">
            <For each={countryFacts(country())}>{(fact) => <li>{fact}</li>}</For>
          </ul>
        </div>
      )}
    </Show>
  );
}
