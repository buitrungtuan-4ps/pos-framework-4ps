// The choices an item needs before it can be sold (ADR-0127, ADR-0291), as a sheet over the whole
// screen on every device class, a terminal included (ADR-0321 decision 2).
//
// A native `<dialog>` opened with `showModal()`: it sits in the top layer, everything under it is
// inert, and Escape cancels, all by the browser. On a terminal the bill stays readable under the
// wash but cannot be pressed, so Send and Take payment do nothing mid-choice no longer happens. The
// dialog is the wash itself, the whole viewport; the sheet is pinned to its bottom, where the thumb
// that tapped the dish is, and a tap on the wash cancels, as Cancel does.
//
// Add is never disabled. Pressed while a group still needs a choice, it moves focus to the first
// such group, in the order the sheet draws them, and that group says what it is short. A disabled
// Add said nothing about why. The edge stays the authority; this only keeps its refusal off a
// guest's eyeline.

import { createEffect, createSignal, type JSX, Show } from "solid-js";

import type { MenuItemResponse } from "../api/schemas";
import { t } from "../i18n";
import { type Choice, firstGap, type Gap, type MenuView, unitPriceWith } from "../state/options";
import { formatAmount } from "../state/store";

export function ItemChooser(props: {
  item: MenuItemResponse;
  choices: Choice[];
  menu: MenuView;
  error: string | null;
  /** The choices themselves (`./OptionSheet`), told which group a press of Add found short. */
  children: (gap: () => Gap | undefined) => JSX.Element;
  onConfirm: () => void;
  onCancel: () => void;
}) {
  let dialog: HTMLDialogElement | undefined;
  // The group the last press of Add found short, shown while it is still the first one short: once
  // it is satisfied the word goes, and the next press names the next.
  const [pressed, setPressed] = createSignal<Gap | undefined>(undefined);
  const gap = () => {
    const was = pressed();
    const now = firstGap(props.item, props.choices, props.menu);
    return was !== undefined && now !== undefined && now.groupId === was.groupId && now.parent === was.parent ? now : undefined;
  };

  // Opened modal once it is in the document; leaving the document takes it out of the top layer.
  createEffect(() => {
    if (dialog !== undefined && dialog.isConnected && !dialog.open) {
      dialog.showModal();
    }
  });

  const confirmItem = () => {
    const short = firstGap(props.item, props.choices, props.menu);
    if (short === undefined) {
      props.onConfirm();
      return;
    }
    setPressed(short);
    requestAnimationFrame(() => {
      const group = dialog?.querySelector<HTMLElement>("[data-choice-gap]");
      group?.scrollIntoView({ block: "nearest" });
      group?.focus({ preventScroll: true });
    });
  };

  const title = () => t("order.choose_title", { item: props.item.display_name });
  return (
    <dialog
      ref={(element) => (dialog = element)}
      class="m-0 h-full max-h-none w-full max-w-none flex-col justify-end open:flex bg-canvas/70 p-0 text-ink backdrop:bg-transparent"
      aria-label={title()}
      onCancel={(event) => {
        event.preventDefault();
        props.onCancel();
      }}
      onClick={(event) => {
        if (event.target === event.currentTarget) {
          props.onCancel();
        }
      }}
    >
      <div class="flex max-h-(--size-sheet-max-block) flex-col rounded-t-token border-t border-line bg-surface shadow-overlay">
        {/* The choices scroll inside the sheet and the two buttons under them do not, so a screen
            shorter than the choices, a phone on its side, still shows Add. */}
        <div class="min-h-0 overflow-y-auto p-4 pb-0">
          {/* Focus starts on the heading, not on the first choice, so opening the sheet chooses
              nothing and lights no option (ADR-0321 decision 10). */}
          <h2 class="font-semibold outline-none" tabindex={-1} autofocus>
            {title()}
          </h2>
          {props.children(gap)}
          <Show when={props.error}>
            {(message) => (
              <p class="mt-3 rounded-token border border-danger px-3 py-2 text-danger" role="alert">
                {message()}
              </p>
            )}
          </Show>
        </div>
        <div class="p-4 pt-0">
          <button
            type="button"
            class="mt-4 min-h-money w-full rounded-token bg-primary px-4 font-semibold text-primary-ink"
            data-step="confirmItem"
            onClick={() => confirmItem()}
          >
            {t("order.choose_add_price", { price: formatAmount(unitPriceWith(props.item, props.choices, props.menu)) })}
          </button>
          <button type="button" class="mt-2 min-h-touch w-full rounded-token border border-line px-3 text-sm" onClick={() => props.onCancel()}>
            {t("common.cancel")}
          </button>
        </div>
      </div>
    </dialog>
  );
}
