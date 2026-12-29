// Where a screen's refusal is drawn: on the page, or inside the panel that is open over it.
//
// A screen with a drawer used to hold one message and draw it at the top of the page, so "a name is
// required" appeared behind the drawer's scrim and Save looked like a dead button. The message now
// goes to whichever of the two the person is looking at.

import { type Accessor, createEffect, createSignal, on, untrack } from "solid-js";

export type ScreenError = {
  /** The page's own message, for its banner. */
  readonly pageError: Accessor<string>;
  /** The open panel's message, for `Drawer`'s or `Modal`'s `error`. */
  readonly panelError: Accessor<string>;
  /** Puts `message` in the open panel, or on the page when none is open; `""` clears it there. */
  readonly setError: (message: string) => void;
};

/**
 * One screen's refusals. `panelOpen` is read only after the screen has run, so it may name signals
 * declared further down. A panel opens without a message, whatever the last one ended on.
 */
export function createScreenError(panelOpen: () => boolean): ScreenError {
  const [pageError, setPageError] = createSignal("");
  const [panelError, setPanelError] = createSignal("");
  createEffect(on(panelOpen, () => setPanelError(""), { defer: true }));
  return {
    pageError,
    panelError,
    setError: (message) => {
      // Untracked: a screen clears its message inside the effect that loads it, and opening a panel
      // must not load the screen again.
      (untrack(panelOpen) ? setPanelError : setPageError)(message);
    },
  };
}
