// The kit's sheet and dialog (`src/kit/Sheet.tsx`, ADR-0320 decision 6, ADR-0321 decision 2): open
// as a modal once drawn, named by their title, focus on the title, Escape and a scrim tap cancel
// while a tap inside does not, and the placement each draws. jsdom has no top layer, so
// `showModal` is stubbed to record the call and set `open`, which is all the component relies on.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createSignal } from "solid-js";
import { render } from "solid-js/web";

import { Dialog, Sheet } from "../src/kit/Sheet";

let dispose: (() => void) | undefined;
const showModal = vi.fn(function (this: HTMLDialogElement) {
  this.setAttribute("open", "");
});

beforeEach(() => {
  Object.defineProperty(HTMLDialogElement.prototype, "showModal", { value: showModal, configurable: true });
  Object.defineProperty(HTMLDialogElement.prototype, "open", {
    get(this: HTMLDialogElement) {
      return this.hasAttribute("open");
    },
    configurable: true,
  });
});

afterEach(() => {
  dispose?.();
  dispose = undefined;
  showModal.mockClear();
  document.body.replaceChildren();
});

function draw(view: () => Node): HTMLElement {
  const target = document.createElement("div");
  document.body.append(target);
  dispose = render(() => view(), target);
  return target;
}

const settle = () => new Promise<void>((resolve) => queueMicrotask(resolve));

function body(text: string): HTMLElement {
  const element = document.createElement("p");
  element.textContent = text;
  return element;
}

describe("a sheet", () => {
  it("opens as a modal once drawn, named by its title, with focus to start on the title", async () => {
    const target = draw(() => Sheet({ title: "Void Margherita", onCancel: () => undefined, children: body("reasons"), "data-outcome": "void-sheet" }) as Node);
    await settle();
    const dialog = target.querySelector("dialog");
    expect(showModal).toHaveBeenCalledTimes(1);
    expect(dialog?.open).toBe(true);
    expect(dialog?.dataset["outcome"]).toBe("void-sheet");
    const title = dialog?.querySelector("h2");
    expect(title?.textContent).toBe("Void Margherita");
    expect(dialog?.getAttribute("aria-labelledby")).toBe(title?.id);
    expect(title?.hasAttribute("autofocus") === true || title?.autofocus === true).toBe(true);
  });

  it("cancels on Escape and on a tap on the scrim, but not on a tap inside", async () => {
    const onCancel = vi.fn();
    const target = draw(() => Sheet({ title: "T", onCancel, children: body("inside") }) as Node);
    await settle();
    const dialog = target.querySelector("dialog");
    const cancel = new Event("cancel", { cancelable: true });
    dialog?.dispatchEvent(cancel);
    expect(cancel.defaultPrevented).toBe(true);
    expect(onCancel).toHaveBeenCalledTimes(1);
    target.querySelector("p")?.click();
    expect(onCancel).toHaveBeenCalledTimes(1);
    dialog?.click();
    expect(onCancel).toHaveBeenCalledTimes(2);
  });

  it("is gone, and so out of the top layer, when its caller stops drawing it", async () => {
    const [shown, setShown] = createSignal(true);
    // A function child is a reactive one: the sheet is drawn while `shown` holds, as in a `<Show>`.
    const view = () => (shown() ? Sheet({ title: "T", onCancel: () => setShown(false), children: body("x") }) : null);
    const target = draw(() => view as unknown as Node);
    await settle();
    expect(target.querySelector("dialog")).not.toBeNull();
    target.querySelector("dialog")?.click();
    expect(target.querySelector("dialog")).toBeNull();
  });

});

describe("the placements", () => {
  it("sits at the bottom, and at the end side on a terminal; a dialog is centred", async () => {
    const target = draw(() => {
      const holder = document.createElement("div");
      holder.append(
        Sheet({ title: "S", onCancel: () => undefined, children: body("s") }) as Node,
        Dialog({ title: "D", onCancel: () => undefined, children: body("d") }) as Node,
      );
      return holder;
    });
    await settle();
    const [sheet, dialog] = [...target.querySelectorAll("dialog")];
    expect(sheet?.className).toContain("justify-end");
    expect(sheet?.className).toContain("terminal:flex-row");
    expect(sheet?.querySelector("[data-sheet-panel]")?.className).toContain("terminal:border-s");
    expect(dialog?.className).toContain("items-center");
    expect(dialog?.dataset["sheet"]).toBe("dialog");
  });
});
