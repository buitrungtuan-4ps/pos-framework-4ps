// Sheets and dialogs (ADR-0320 decision 6, ADR-0321 decision 2, `docs/ui-ux.md` §2): a native
// `<dialog>` opened with `showModal()`, so the browser gives what a hand-made overlay gets wrong.
// It sits in the top layer, needing no z-index and no portal, and is sized to the viewport, so it
// cannot open off the screen. Everything outside it is inert: on a terminal the bill stays readable
// under the scrim but Send and Take payment cannot be pressed while a sheet is open. Focus is held
// inside it and handed back when it closes. The idle lock opens as a later modal over it
// (`../components/IdleLock.tsx`).
//
// What the kit adds is the geometry and the two ways out the platform does not give:
//
// - **`Sheet`**: at the bottom on a phone and a tablet, where the thumb that opened it is; at the
//   end side, full height, on a terminal, over the menu rather than the bill.
// - **`Dialog`**: centred, only for a blocking confirmation or an approval.
// - Both: a pinned title, a body that scrolls, a pinned footer, at most `--size-sheet-max-block`
//   tall as a bottom sheet. **Escape and a tap on the scrim both cancel**, as the footer's Cancel
//   does: `onCancel`, which the caller answers by taking the sheet away.
//
// **Open while it is drawn.** The caller draws it inside a `<Show>`; it opens as the top modal once
// it is in the document and closes when it leaves. There is no `open` flag to fall out of step
// with what is on screen.
//
// Focus starts on the title, not the first field, so opening a sheet chooses nothing and raises no
// keyboard on a phone (ADR-0321 decision 10). Pure: the title and every label come from the caller.

import { createUniqueId, type JSX } from "solid-js";

type Placement = "sheet" | "dialog";

/** Where the panel sits in the viewport-sized `<dialog>`, which is itself the scrim. */
const SCRIM: Record<Placement, string> = {
  sheet: "flex-col justify-end terminal:flex-row",
  dialog: "flex-col items-center justify-center p-4",
};

/** The panel's own shape, at each placement. */
const PANEL: Record<Placement, string> = {
  sheet:
    "w-full max-h-(--size-sheet-max-block) rounded-t-token border-t terminal:h-full terminal:max-h-none terminal:max-w-md terminal:rounded-none terminal:border-t-0 terminal:border-s",
  dialog: "w-full max-w-md max-h-full rounded-token border",
};

/**
 * The panel inside the dialog: title, scrolling body, pinned footer. Drawn alone by the gallery,
 * which cannot photograph a modal; on a screen it is only ever inside `Sheet` or `Dialog`.
 */
export function SheetPanel(props: {
  title: string;
  /** The title's id, which the dialog is labelled by. */
  titleId: string;
  placement: Placement;
  /** Takes focus as the dialog opens; left off where the panel is drawn in a page. */
  autofocus?: boolean;
  /** The acts that end the sheet: a `ReasonList`, or a primary and Cancel. */
  footer?: JSX.Element;
  children: JSX.Element;
}): JSX.Element {
  return (
    <div class={`flex flex-col border-line bg-surface text-ink shadow-overlay ${PANEL[props.placement]}`} data-sheet-panel={props.placement}>
      <h2 id={props.titleId} class="shrink-0 p-4 pb-2 font-semibold outline-none" tabindex={-1} autofocus={props.autofocus === true}>
        {props.title}
      </h2>
      <div class="min-h-0 flex-1 overflow-y-auto px-4">{props.children}</div>
      <div class="shrink-0 p-4 pt-2">{props.footer}</div>
    </div>
  );
}

/** Opens a dialog as the top modal once it is in the document; a `ref` runs before insertion. */
function openModal(dialog: HTMLDialogElement): void {
  queueMicrotask(() => {
    if (dialog.isConnected && !dialog.open) {
      dialog.showModal();
    }
  });
}

function Modal(props: {
  placement: Placement;
  title: string;
  onCancel: () => void;
  footer?: JSX.Element;
  "data-outcome"?: string;
  children: JSX.Element;
}): JSX.Element {
  const titleId = `sheet-title-${createUniqueId()}`;
  return (
    <dialog
      ref={openModal}
      class={`m-0 h-full max-h-none w-full max-w-none border-0 bg-scrim p-0 text-ink open:flex backdrop:bg-transparent ${SCRIM[props.placement]}`}
      aria-labelledby={titleId}
      data-sheet={props.placement}
      data-outcome={props["data-outcome"]}
      onCancel={(event) => {
        // Escape: the caller decides, by taking the sheet away, so its state is cleared one way.
        event.preventDefault();
        props.onCancel();
      }}
      onClick={(event) => {
        if (event.target === event.currentTarget) {
          props.onCancel();
        }
      }}
    >
      <SheetPanel title={props.title} titleId={titleId} placement={props.placement} footer={props.footer} autofocus>
        {props.children}
      </SheetPanel>
    </dialog>
  );
}

/** A modal sheet: bottom on phone and tablet, end side on a terminal. Open while drawn. */
export function Sheet(props: {
  /** The sheet's title, in the operator's language; the dialog is named by it. */
  title: string;
  /** Escape, a tap on the scrim: the caller takes the sheet away. */
  onCancel: () => void;
  footer?: JSX.Element;
  "data-outcome"?: string;
  children: JSX.Element;
}): JSX.Element {
  return (
    <Modal placement="sheet" title={props.title} onCancel={props.onCancel} footer={props.footer} data-outcome={props["data-outcome"]}>
      {props.children}
    </Modal>
  );
}

/** A centred modal dialog, for a blocking confirmation or an approval only. Open while drawn. */
export function Dialog(props: {
  title: string;
  onCancel: () => void;
  footer?: JSX.Element;
  "data-outcome"?: string;
  children: JSX.Element;
}): JSX.Element {
  return (
    <Modal placement="dialog" title={props.title} onCancel={props.onCancel} footer={props.footer} data-outcome={props["data-outcome"]}>
      {props.children}
    </Modal>
  );
}
