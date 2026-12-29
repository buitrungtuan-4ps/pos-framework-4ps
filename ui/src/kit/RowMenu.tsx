// A row's menu (`docs/ui-ux.md` §2): the rare acts on one row, behind its `⋯`, so the row keeps one
// line of controls. Opened, the acts are a strip under the row, in the flow (the `ListRow` wraps),
// brought into view in the frame it is drawn, so the menu cannot open off the screen.
//
// Controlled, as the kit's overlays are: the caller holds `open` and is told the change it asks for.
// `expanded` is for a caller whose act opens a panel of its own in place of the strip, so the `⋯`
// still says something is open; it is `open` unless given. Pure: the caller passes the name, which
// labels both the `⋯` and the strip, and the acts as children.

import { Show, type JSX } from "solid-js";

import { reveal } from "../lib/reveal";
import { createPress } from "../../../packages/ui-kit/src/press";

export function RowMenu(props: {
  /** The menu's name, for the `⋯` and the strip: "Options for Margherita". */
  readonly label: string;
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  /** Whether the `⋯` says something is open; `open` unless given. */
  readonly expanded?: boolean;
  /** The name of the tap on the `⋯`, for the step gate (ADR-0109). */
  readonly openStep?: string;
  /** The acts, each a button. */
  readonly children: JSX.Element;
}): JSX.Element {
  return (
    <>
      <button
        type="button"
        ref={createPress()}
        class="min-h-touch w-touch rounded-token border border-line text-lg text-ink-muted touch-manipulation data-pressed:bg-surface-raised"
        aria-label={props.label}
        aria-expanded={props.expanded ?? props.open}
        data-step={props.openStep}
        onClick={() => props.onOpenChange(!props.open)}
      >
        {"⋯"}
      </button>
      <Show when={props.open}>
        <div ref={reveal} class="flex basis-full flex-wrap gap-2" role="group" aria-label={props.label}>
          {props.children}
        </div>
      </Show>
    </>
  );
}
