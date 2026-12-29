// Choosing one store, brand or group out of a chain's: a list that is searched rather than scrolled.
//
// These were native selects. A chain of a thousand stores is a thousand rows in one, and its only
// search is the first letters of the name, which every store of a chain shares.

import { t } from "../i18n";
import { ComboboxField, type PickerOption } from "./ui";

export function PlaceField(props: {
  label: string;
  value: string;
  options: readonly PickerOption[];
  onChange: (value: string) => void;
  /** Already-translated. What is shown with nothing chosen. */
  placeholder: string;
  /** Whether choosing nothing is a choice of its own, listed first under `placeholder`'s words. */
  optional?: boolean;
  hint?: string;
}) {
  const options = () => (props.optional ? [{ value: "", label: props.placeholder }, ...props.options] : props.options);
  return (
    <ComboboxField
      label={props.label}
      value={props.value}
      options={options()}
      onChange={props.onChange}
      placeholder={props.placeholder}
      searchLabel={t("context.search")}
      emptyLabel={t("picker.noMatch")}
      {...(props.hint === undefined ? {} : { hint: props.hint })}
    />
  );
}
