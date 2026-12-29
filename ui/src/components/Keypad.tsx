// A numeric keypad for entering money on a till with no keyboard.
//
// `docs/ui-ux.md` has asked for "a large numeric keypad for cash" since it was written, and the
// quick-cash denomination buttons beside it were built while this was not. The gap is not cosmetic.
// `inputmode="numeric"` asks the *platform* for a keypad, which a phone and a tablet always provide
// and a fixed 13"+ terminal — the class §9 names, and the machine a counter is run from — provides
// only if its on-screen keyboard is enabled. Where it is not, the float field cannot be filled and
// the shift cannot be opened. Asking the platform is the dependency; drawing the keys is not.
//
// Digits only, with no decimal key, because that is what the fields it serves accept: `parseWhole`
// takes whole units and multiplies by the currency's exponent, so a cashier types 100000 for a
// hundred thousand đồng and 261 for two hundred and sixty-one rupees. A decimal key would offer a
// figure the parser refuses.
//
// Where the currency has no minor unit (đồng, yen) every amount a cashier types ends in zeros, so
// the pad adds a `000` key: 150,000₫ is `1`, `5`, `000` rather than six taps. It sits in a fourth
// column, beside a wide `0`, so the pad keeps its height on a phone. Where the field is a pile of
// cash being counted or handed over (`notes`), a row of the store's own banknotes above the digits
// adds one note to what is typed: the float, cash paid in or out, and the count.
//
// The keys themselves are the kit's `Keypad` (`../kit/Keypad.tsx`), which is pure: this reads what
// the store decides (the exponent, the notes) and the words, and hands them over.
//
// It does not replace the text input it sits under. A terminal with a USB keyboard, a tablet with an
// OS keypad and the browser gate all still type into that field, and taking it away would trade one
// device class's problem for another's.

import { t } from "../i18n";
import { Keypad as Pad, type NoteKey } from "../kit/Keypad";
import { money } from "../lib/money";
import { cashDenominations, currencyExponent, formatAmount, storeCurrency, wholeUnit } from "../state/store";

/** How many of the store's notes the `notes` row offers: its largest, so one row fits a phone. */
const NOTE_KEYS = 4;

export function Keypad(props: {
  /** The digits entered so far. */
  value: string;
  /** Called with the next value; the caller owns the state, as it owns the field. */
  onChange: (next: string) => void;
  /** Offer the store's banknotes as keys that add one note to the amount. */
  notes?: boolean;
  /** What the field holds: an amount of money (the default) or a percentage, which has no `000`. */
  mode?: "amount" | "percent";
  /** The id of the field the pad types into, which it names and that field marks (`data-bound`). */
  target?: string;
  /** The step gate's handle, when a declared flow presses this. */
  "data-step"?: string;
}) {
  // A percentage is at most 100, so `000` would only ever type a figure the field refuses.
  const thousands = () => currencyExponent() === 0 && props.mode !== "percent";
  // The store's notes in whole units, which is what the field holds; a coin smaller than one unit
  // is not a figure the field can type, so it is left off.
  const notes = (): NoteKey[] => {
    const unit = wholeUnit();
    return props.notes === true && unit !== null
      ? [...cashDenominations()]
          .filter((note) => note > 0 && note % unit === 0)
          .sort((a, b) => a - b)
          .slice(-NOTE_KEYS)
          .map((note) => ({ label: t("keypad.add_note", { amount: formatAmount(money(storeCurrency(), note)) }), units: note / unit }))
      : [];
  };
  return (
    <Pad
      value={props.value}
      onChange={props.onChange}
      words={{ label: t("keypad.aria_label"), clear: t("keypad.clear"), clearShort: t("keypad.clear_short"), backspace: t("keypad.backspace") }}
      thousands={thousands()}
      notes={notes()}
      target={props.target}
      data-step={props["data-step"]}
    />
  );
}
