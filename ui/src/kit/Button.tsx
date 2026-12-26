// The till's button (ADR-0320 decision 5, `docs/ui-ux.md` §2): the one place a button's size,
// shape, colour and pressed paint are written, where the till had over a hundred spellings of them.
//
// Three kinds: `primary`, the act a screen or a sheet ends with, in `--primary` (never the brand
// accent, `scripts/token-roles.mjs`); `danger`, in `--danger`, only for the act inside a
// confirmation that cannot be taken back (retire a device, release a till), never for the button
// that opens the confirmation; and `secondary`, a bordered button for everything else. Every kind
// takes the one focus ring in `--focus` (`../app.css`), never a ring in its own colour. Two heights: `touch` (48 px) for most, `money` for an act that takes
// or moves money. The label stays on one line; a count beside it is a badge, never a wrapped label.
//
// The press is painted from `data-pressed` (`./press.ts`), not `:active`, and `touch-action:
// manipulation` takes the double-tap zoom's delay off the tap. `busy` keeps the button's width and
// label, says so to a screen reader, and takes no tap, so a second press cannot send an act twice.
//
// Pure: no store, no words of its own. The caller passes the label as children and may pass
// `class` for placement only (margins, width in its row, its place in a grid).

import type { JSX } from "solid-js";

import { createPress } from "./press";

const BASE =
  "inline-flex items-center justify-center gap-2 rounded-token px-3 touch-manipulation whitespace-nowrap disabled:opacity-50";

const KIND = {
  primary: "bg-primary font-semibold text-primary-ink data-pressed:opacity-80",
  danger: "bg-danger font-semibold text-danger-ink data-pressed:opacity-80",
  secondary: "border border-line bg-surface text-ink data-pressed:bg-surface-raised",
} as const;

const HEIGHT = { touch: "min-h-touch", money: "min-h-money" } as const;

export function Button(props: {
  /** The label, in the operator's language. */
  children: JSX.Element;
  onClick: () => void;
  /** `secondary` unless given. */
  kind?: keyof typeof KIND;
  /** `touch` unless given. */
  height?: keyof typeof HEIGHT;
  disabled?: boolean;
  /** The act is out: the button keeps its place and takes no tap. */
  busy?: boolean;
  id?: string;
  /** Where the label alone does not say enough, as for a symbol. */
  "aria-label"?: string;
  /** The id of the line that says why the button is disabled, where one does. */
  "aria-describedby"?: string;
  /** For a button that opens or closes something drawn beside it; absent where it does not. */
  "aria-expanded"?: boolean;
  /** Placement only (ADR-0320 decision 5). */
  class?: string;
  "data-step"?: string;
  "data-outcome"?: string;
}): JSX.Element {
  return (
    <button
      ref={createPress()}
      type="button"
      id={props.id}
      class={`${BASE} ${KIND[props.kind ?? "secondary"]} ${HEIGHT[props.height ?? "touch"]} ${props.class ?? ""}`}
      disabled={props.disabled === true || props.busy === true}
      aria-busy={props.busy === true ? true : undefined}
      aria-label={props["aria-label"]}
      aria-describedby={props["aria-describedby"]}
      aria-expanded={props["aria-expanded"]}
      data-step={props["data-step"]}
      data-outcome={props["data-outcome"]}
      onClick={() => props.onClick()}
    >
      {props.children}
    </button>
  );
}
