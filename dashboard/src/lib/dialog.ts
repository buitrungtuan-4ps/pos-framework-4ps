// What every modal of the console shares (ADR-0320 decision 6): a native `<dialog>` opened with
// `showModal()`, as the till's sheets are, so the browser gives what a hand-made overlay got wrong.
// It sits above everything with no z-index, the page behind it is inert, Tab stays inside, and the
// focus goes back where it was.
//
// Added here is what the platform does not do:
//
// - the focus still finds its way back when what opened the dialog is gone by then, as a row menu's
//   entry is: it goes to the nearest thing left around it;
// - only the dialog on top answers Escape, so a confirmation does not close the drawer under it;
// - a press on the scrim closes only when it began there. Selecting a field's text and letting go
//   outside used to close the form with everything typed in it.

import { createSignal, onCleanup, onMount } from "solid-js";

const [stack, setStack] = createSignal<readonly HTMLDialogElement[]>([]);

/** The dialog on top, if one is open. Everything outside it is inert, a toast included. */
export const topDialog = (): HTMLDialogElement | undefined => stack().at(-1);

const FOCUSABLE = "button, a[href], input, select, textarea, [tabindex]";

/** `element` and what it is in, from the inside out. */
function trail(element: Element | null): readonly Element[] {
  const found: Element[] = [];
  for (let at = element; at !== null && at !== document.body; at = at.parentElement) {
    found.push(at);
  }
  return found;
}

/** Puts the focus on the innermost part of `path` still on the page, or the first control in it. */
function focusNear(path: readonly Element[]): void {
  const left = path.find((element) => element.isConnected);
  const to = left?.matches(FOCUSABLE) ? left : left?.querySelector(FOCUSABLE);
  (to as HTMLElement | null | undefined)?.focus();
}

/**
 * Makes the `<dialog>` given `ref` a modal for as long as the component is mounted. `close` is what
 * Escape and a press on the scrim ask for; the caller answers by taking the dialog away, or not.
 */
export function useDialog(close: () => void) {
  const opener = trail(document.activeElement);
  let dialog!: HTMLDialogElement;
  let pressedScrim = false;
  let leaving = false;

  const open = () => {
    if (dialog.isConnected && !dialog.open) {
      dialog.showModal();
    }
  };
  onMount(() => {
    open();
    setStack((current) => [...current, dialog]);
  });
  onCleanup(() => {
    leaving = true;
    setStack((current) => current.filter((one) => one !== dialog));
    dialog.close();
    if (opener.length > 0 && document.activeElement !== opener[0]) {
      focusNear(opener);
    }
  });

  // On the window rather than the dialog: the focus falls to the page when the control that held it
  // is taken away, and Escape must work from there too.
  const onKey = (event: KeyboardEvent) => {
    if (event.key === "Escape" && !event.defaultPrevented && topDialog() === dialog) {
      event.preventDefault();
      close();
    }
  };
  window.addEventListener("keydown", onKey);
  onCleanup(() => window.removeEventListener("keydown", onKey));

  return {
    ref: (element: HTMLDialogElement) => {
      dialog = element;
    },
    /** The browser's own way out (Back on a phone): the caller decides, as for Escape. */
    onCancel: (event: Event) => {
      event.preventDefault();
      close();
    },
    /** The browser may close a dialog without asking twice; one still wanted is opened again. */
    onClose: () => {
      if (!leaving) {
        close();
        queueMicrotask(() => leaving || open());
      }
    },
    onPointerDown: (event: PointerEvent) => {
      pressedScrim = event.target === event.currentTarget;
    },
    onClick: (event: MouseEvent) => {
      if (pressedScrim && event.target === event.currentTarget) {
        close();
      }
      pressedScrim = false;
    },
  };
}
