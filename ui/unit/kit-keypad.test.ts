// The kit's money pad (`src/kit/Keypad.tsx`, migration plan step 3.2): what a key press makes of
// what is typed, the keys the caller asks for, and the field the pad says it types into.

import { afterEach, describe, expect, it } from "vitest";
import { createSignal } from "solid-js";
import { render } from "solid-js/web";

import { Keypad, pressDigits } from "../src/kit/Keypad";

const WORDS = { label: "Keypad", clear: "Clear", clearShort: "C", backspace: "Back" } as const;

let dispose: (() => void) | undefined;

afterEach(() => {
  dispose?.();
  dispose = undefined;
  document.body.replaceChildren();
});

/** The pad over a signal, with `options` as its other props; what was typed is read back. */
function drawPad(options: { thousands?: boolean; notes?: { label: string; units: number }[]; target?: string } = {}) {
  const [value, setValue] = createSignal("");
  const target = document.createElement("div");
  document.body.append(target);
  dispose = render(
    () =>
      Keypad({
        get value() {
          return value();
        },
        onChange: setValue,
        words: WORDS,
        ...options,
      }) as Node,
    target,
  );
  const key = (name: string) =>
    [...target.querySelectorAll<HTMLButtonElement>("button")].find((button) => (button.getAttribute("aria-label") ?? button.textContent) === name);
  return { target, value, key };
}

describe("pressing a key", () => {
  it("drops a leading zero, and a run of zeros on nothing is one zero", () => {
    expect(pressDigits("", "5")).toBe("5");
    expect(pressDigits("0", "5")).toBe("5");
    expect(pressDigits("", "000")).toBe("0");
    expect(pressDigits("15", "000")).toBe("15000");
  });
});

describe("the pad", () => {
  it("types, clears and takes back a digit, and never takes the caret from the field", () => {
    const { key, value } = drawPad();
    key("1")?.click();
    key("0")?.click();
    expect(value()).toBe("10");
    key("Back")?.click();
    expect(value()).toBe("1");
    key("Clear")?.click();
    expect(value()).toBe("");
    const press = new PointerEvent("pointerdown", { cancelable: true, bubbles: true });
    key("7")?.dispatchEvent(press);
    expect(press.defaultPrevented).toBe(true);
  });

  it("offers 000 only when asked, and a note key adds one note in whole units", () => {
    expect(drawPad().key("000")).toBeUndefined();
    dispose?.();
    const { key, value } = drawPad({ thousands: true, notes: [{ label: "+500", units: 500 }] });
    key("000")?.click();
    expect(value()).toBe("0");
    key("+500")?.click();
    key("+500")?.click();
    expect(value()).toBe("1000");
  });

  it("names the field it types into", () => {
    const { target } = drawPad({ target: "typed-tender" });
    const group = target.querySelector("[role=group]");
    expect(group?.getAttribute("aria-label")).toBe("Keypad");
    expect(group?.getAttribute("aria-controls")).toBe("typed-tender");
    expect(group?.getAttribute("data-bound-to")).toBe("typed-tender");
  });
});
