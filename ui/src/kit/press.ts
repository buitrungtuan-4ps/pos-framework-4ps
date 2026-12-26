// The pressed state of a control on a touch screen (`docs/ui-ux.md` §2, ADR-0320 decision 5).
//
// CSS `:active` is the obvious way to paint a press, and on a touch WebView it is the wrong one:
// inside a scroll container the browser waits to learn whether the finger is scrolling before it
// sets `:active`, and drops it when the finger lifts quickly, so a tap on a busy till often paints
// nothing at all. A press the operator cannot see is a tap they repeat.
//
// So the press is the element's own: `data-pressed` is set on `pointerdown` and cleared on
// `pointerup`, `pointercancel` and `pointerleave`. A scroll that takes the gesture over sends
// `pointercancel`, so a finger that scrolls does not leave the control painted pressed. The
// attribute is written straight onto the element rather than through a signal: it is paint, and
// it must land in the same frame as the touch without waking anything reactive (ADR-0208).

const RELEASES = ["pointerup", "pointercancel", "pointerleave"] as const;

/**
 * A `ref` callback that gives an element its pressed state: `ref={createPress()}`. The listeners
 * live as long as the element, so there is nothing to clean up.
 */
export function createPress(): (element: HTMLElement) => void {
  return (element) => {
    const release = () => {
      delete element.dataset["pressed"];
    };
    element.addEventListener(
      "pointerdown",
      (event) => {
        // The primary button of a mouse, or any touch or pen; never a disabled control.
        if ((event.pointerType === "mouse" && event.button !== 0) || element.matches(":disabled")) {
          return;
        }
        element.dataset["pressed"] = "";
      },
      { passive: true },
    );
    for (const name of RELEASES) {
      element.addEventListener(name, release, { passive: true });
    }
  };
}
