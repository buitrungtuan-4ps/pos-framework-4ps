// A panel that a tap opens is brought on screen in the frame it is first drawn.
//
// The rare acts — a void, a discount, a comp, a waived fee, a bill's void — open their panel under
// the button that asked for it. On a terminal that is on screen. On a phone the pay screen and a long
// order are taller than the screen, so the panel opened below its bottom edge: the waiter tapped
// **Void this bill** and saw nothing happen, with the manager's code and PIN out of sight
// (ADR-0304 decision 3). `ref={reveal}` scrolls the panel the least distance that shows it, and
// does nothing where it is already in view, so a terminal does not move.
//
// The scroll waits for the next animation frame, because a ref runs before the element is in the
// document; that frame is the panel's first, so it is drawn already in view. No smooth scrolling:
// the panel is there at once, as everything a tap opens is (ADR-0197).

/** Scrolls `element` into view, by the least distance, once it is in the document. */
export function reveal(element: HTMLElement): void {
  if (typeof requestAnimationFrame !== "function") {
    return;
  }
  requestAnimationFrame(() => {
    if (element.isConnected && typeof element.scrollIntoView === "function") {
      element.scrollIntoView({ block: "nearest", inline: "nearest" });
    }
  });
}
