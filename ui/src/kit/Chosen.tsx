// How a key or a row says it is the one chosen (`docs/ui-ux.md` §2, Semantic colour): the selection
// tint and a check. A border that only changed hue said it by colour alone (WCAG 1.4.1), and in the
// accent's red it read as an error.
//
// `chosen` is the classes for a control that is or is not chosen. `Check` is the mark: beside a label
// that is a row's first word, or, `corner`, in the top corner of a `relative` key whose label is
// centred, so choosing a key moves nothing.

import type { JSX } from "solid-js";

/** The ground, border and ink of a control that is chosen, or is not. */
export function chosen(on: boolean): string {
  return on ? "border-selected-ink bg-selected font-semibold text-selected-ink" : "border-line bg-surface";
}

export function Check(props: { readonly corner?: boolean }): JSX.Element {
  return (
    <svg class={props.corner === true ? "absolute end-1 top-1 size-3.5" : "inline size-4 shrink-0"} viewBox="0 0 16 16" fill="none" aria-hidden="true" data-check="">
      <path d="M3 8.5l3 3 7-7" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" />
    </svg>
  );
}
