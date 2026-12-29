// How many of something, with the two taps that change it (`docs/ui-ux.md` §2): `−`, the count,
// `+`. On the order screen it is a bill line's quantity while the line is still the cashier's to
// change, and `−` at one takes the line off (ADR-0263), so the caller says what `−` does and what it
// is called at each count rather than the stepper deciding it.
//
// Each key is a 48 px target that paints its press from `data-pressed`
// (`packages/ui-kit/src/press.ts`), as the kit's `Button` does. Pure: the caller passes the count
// already formatted, the keys' accessible names and the replay marks.

import type { JSX } from "solid-js";

import { createPress } from "../../../packages/ui-kit/src/press";

const KEY =
  "min-h-touch w-touch rounded-token border border-line text-lg text-ink touch-manipulation data-pressed:bg-surface-raised";

export function Stepper(props: {
  /** The count, already formatted. */
  readonly value: string;
  /** `−`'s accessible name: "One fewer Margherita", or "Remove Margherita" where it takes the line off. */
  readonly decreaseLabel: string;
  /** `+`'s accessible name. */
  readonly increaseLabel: string;
  readonly onDecrease: () => void;
  readonly onIncrease: () => void;
  /** Replay marks: each key's `data-step`, and the count's `data-outcome`. */
  readonly decreaseStep?: string | undefined;
  readonly increaseStep?: string;
  readonly "data-outcome"?: string;
}): JSX.Element {
  return (
    <span class="inline-flex items-center gap-1">
      <button type="button" ref={createPress()} class={KEY} aria-label={props.decreaseLabel} data-step={props.decreaseStep} onClick={() => props.onDecrease()}>
        {"−"}
      </button>
      <span class="w-8 text-center tabular-nums" data-outcome={props["data-outcome"]}>
        {props.value}
      </span>
      <button type="button" ref={createPress()} class={KEY} aria-label={props.increaseLabel} data-step={props.increaseStep} onClick={() => props.onIncrease()}>
        {"+"}
      </button>
    </span>
  );
}
