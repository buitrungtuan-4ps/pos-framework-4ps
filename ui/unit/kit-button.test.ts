// The kit's button and its pressed state (`src/kit/Button.tsx`, `src/kit/press.ts`, ADR-0320
// decision 5): the press painted from `data-pressed` set on `pointerdown`, cleared on release or a
// cancelled gesture, never on a disabled button; `busy` taking no tap.

import { afterEach, describe, expect, it, vi } from "vitest";
import { render } from "solid-js/web";

import { Button } from "../src/kit/Button";

let dispose: (() => void) | undefined;

afterEach(() => {
  dispose?.();
  dispose = undefined;
  document.body.replaceChildren();
});

function draw(props: Partial<Parameters<typeof Button>[0]> & { onClick: () => void }): HTMLButtonElement {
  const target = document.createElement("div");
  document.body.append(target);
  dispose = render(() => Button({ children: "Label", ...props }), target);
  const button = target.querySelector("button");
  if (button === null) {
    throw new Error("no button drawn");
  }
  return button;
}

/** A pointer event jsdom can dispatch: it has no `PointerEvent`, so a mouse event named like one. */
function pointer(type: string, init: { button?: number; pointerType?: string } = {}): Event {
  const event = new MouseEvent(type, { bubbles: true, button: init.button ?? 0 });
  Object.defineProperty(event, "pointerType", { value: init.pointerType ?? "touch" });
  return event;
}

describe("the press", () => {
  it("is painted from pointerdown until the finger lifts", () => {
    const button = draw({ onClick: () => undefined });
    expect(button.hasAttribute("data-pressed")).toBe(false);
    button.dispatchEvent(pointer("pointerdown"));
    expect(button.hasAttribute("data-pressed")).toBe(true);
    button.dispatchEvent(pointer("pointerup"));
    expect(button.hasAttribute("data-pressed")).toBe(false);
  });

  it("is cleared when a scroll takes the gesture over, or the finger slides off", () => {
    const button = draw({ onClick: () => undefined });
    for (const release of ["pointercancel", "pointerleave"]) {
      button.dispatchEvent(pointer("pointerdown"));
      button.dispatchEvent(pointer(release));
      expect(button.hasAttribute("data-pressed"), release).toBe(false);
    }
  });

  it("is not painted on a disabled button, or by a mouse's other buttons", () => {
    const disabled = draw({ onClick: () => undefined, disabled: true });
    disabled.dispatchEvent(pointer("pointerdown"));
    expect(disabled.hasAttribute("data-pressed")).toBe(false);
    dispose?.();
    document.body.replaceChildren();
    const button = draw({ onClick: () => undefined });
    button.dispatchEvent(pointer("pointerdown", { pointerType: "mouse", button: 2 }));
    expect(button.hasAttribute("data-pressed")).toBe(false);
  });
});

describe("the button", () => {
  it("is a plain button that calls its act, with the step mark it is given", () => {
    const act = vi.fn();
    const button = draw({ onClick: act, "data-step": "dismissRefusal" });
    expect(button.type).toBe("button");
    expect(button.dataset["step"]).toBe("dismissRefusal");
    expect(button.className).toContain("touch-manipulation");
    button.click();
    expect(act).toHaveBeenCalledTimes(1);
  });

  it("takes no tap while its act is out, and says so", () => {
    const act = vi.fn();
    const button = draw({ onClick: act, busy: true });
    button.click();
    expect(act).not.toHaveBeenCalled();
    expect(button.getAttribute("aria-busy")).toBe("true");
    expect(button.textContent).toBe("Label");
  });

  it("paints a primary in --primary at the money height when asked, and a secondary bordered", () => {
    const primary = draw({ onClick: () => undefined, kind: "primary", height: "money" });
    expect(primary.className).toContain("bg-primary");
    expect(primary.className).toContain("min-h-money");
    dispose?.();
    document.body.replaceChildren();
    const secondary = draw({ onClick: () => undefined });
    expect(secondary.className).toContain("border-line");
    expect(secondary.className).toContain("min-h-touch");
  });
});
