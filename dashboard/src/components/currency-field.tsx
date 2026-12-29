// The currency an amount is in, picked from the ones the platform's countries use. It says "choose a
// currency" while none is chosen, rather than showing the first of the list as if it were.

import { t } from "../i18n";
import { knownCurrencies } from "../state/money";
import { SelectField } from "./ui";

export function CurrencyField(props: { value: string; onChange: (code: string) => void }) {
  // One already in use is offered even where no country lists it, so opening a form never changes it.
  const codes = () => [...new Set([...knownCurrencies(), ...(props.value ? [props.value] : [])])].sort();
  return (
    <SelectField
      label={t("catalog.currency")}
      value={props.value}
      options={codes().map((code) => ({ value: code, label: code }))}
      onChange={props.onChange}
      placeholder={props.value ? undefined : t("fees.pickCurrency")}
    />
  );
}
