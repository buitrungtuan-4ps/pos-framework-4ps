// Moves the focus to a panel that a tap put on the screen: what a payment left, a refusal to dismiss,
// a question to answer. The control that was tapped is often gone by then, and with it the focus, so a
// keyboard started again from the top of the page and a screen reader said nothing of what came
// (WCAG 2.4.3, 4.1.3). It also brings a refusal into view inside its pane.
//
// The panel itself takes it, never its first button: a second Enter from the act must not answer it.
// When the panel leaves, the focus goes back to where it was, if that is still there.

import { onCleanup } from "solid-js";

import { afterPaint } from "./after-paint";

/** For a panel's `ref`. Give the panel a role and a label, which is what is read out. */
export function takeFocus(panel: HTMLElement): void {
  // A page that nobody has touched shows its panels as part of itself: the gallery, or a reload.
  if (navigator.userActivation?.hasBeenActive === false) {
    return;
  }
  const before = document.activeElement;
  panel.tabIndex = -1;
  // After the panel is painted: focusing reads the layout, inside the tap's own frame otherwise.
  void afterPaint().then(() => panel.isConnected && panel.focus());
  onCleanup(() => {
    if (panel.contains(document.activeElement) && before instanceof HTMLElement) {
      queueMicrotask(() => before.isConnected && before.focus());
    }
  });
}
