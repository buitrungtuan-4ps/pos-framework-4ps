// A credential field: a badge code or a PIN, typed by a physical keyboard, the platform's keyboard
// or the till's own `CodePad` (`docs/ui-ux.md` §2, "On-screen keyboard"). It is the kit's
// Pin/Code field (ADR-0320 decision 5, migration plan step 3.3), the one a manager's approval is
// typed into.
//
// Two kinds, because the two credentials differ in one way that matters. A `pin` is digits and
// nothing else: it is masked, asks the platform for a numeric keyboard, and drops anything that is
// not a digit as it is typed, the rule sign-in already applies. A `code` is a badge's free text
// (`A01`), shown as typed.
//
// **The field a pad types into is marked** (`bound`): one pad serves a whole sheet and follows the
// field last focused, so the person sees which field the next key reaches even after the caret has
// gone. The mark is the focus colour on the border and `data-bound` for a test, never colour alone
// in meaning: the field's own label says what it is.
//
// Pure, as the kit's rule asks: it reads no store, owns no state and holds no words. The caller
// passes the label and the value and takes each change back.

import type { JSX } from "solid-js";

/** What a `pin` keeps of what was typed: its digits. */
export function pinDigits(text: string): string {
  return text.replace(/\D/g, "");
}

export function PinField(props: {
  /** The input's id, which the label points at and a harness addresses. */
  id: string;
  /** What the field asks for, in the operator's language. */
  label: string;
  /** What has been typed so far. */
  value: string;
  /** Called with the next value; for a `pin`, already reduced to its digits. */
  onInput: (next: string) => void;
  /** `pin`: digits, masked. `code`: free text, shown. */
  kind: "pin" | "code";
  /** The on-screen pad types into this field. */
  bound?: boolean;
  onFocus?: () => void;
  /**
   * What the browser may fill in: `off` unless given. Sign-in names its badge and PIN
   * (`username`, `current-password`); a manager's approval never does, so the browser does not
   * offer the manager's saved PIN to the cashier at the till.
   */
  autocomplete?: "off" | "username" | "current-password";
  /** The input, for a caller that hands the caret back to it (sign-in, after a refusal). */
  ref?: (input: HTMLInputElement) => void;
  /** Placement only (ADR-0320 decision 5). */
  class?: string;
  "data-step"?: string;
}): JSX.Element {
  const border = () => (props.bound === true ? "border-focus" : "border-line");
  return (
    <div class={props.class} data-pin-field={props.kind} data-bound={props.bound === true ? "" : undefined}>
      <label class="block text-sm" for={props.id}>
        {props.label}
      </label>
      <input
        ref={(input) => props.ref?.(input)}
        id={props.id}
        type={props.kind === "pin" ? "password" : "text"}
        inputmode={props.kind === "pin" ? "numeric" : undefined}
        autocomplete={props.autocomplete ?? "off"}
        spellcheck={false}
        class={`mt-1 min-h-touch w-full rounded-token border bg-surface px-2 ${border()}`}
        value={props.value}
        data-step={props["data-step"]}
        onFocus={() => props.onFocus?.()}
        onInput={(event) => {
          const typed = event.currentTarget.value;
          const kept = props.kind === "pin" ? pinDigits(typed) : typed;
          // A letter dropped from a PIN must leave the field, not only the state.
          if (kept !== typed) {
            event.currentTarget.value = kept;
          }
          props.onInput(kept);
        }}
      />
    </div>
  );
}
