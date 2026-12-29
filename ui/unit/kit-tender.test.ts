// The pay screen's kit pieces (`src/kit/`, migration plan step 3.2): a preset that says its choice
// and the amount behind it, and a control whose modes are a radio group with roving focus.

import { afterEach, describe, expect, it } from "vitest";
import { createSignal } from "solid-js";
import { render } from "solid-js/web";

import { SegmentedControl } from "../src/kit/SegmentedControl";
import { TenderKey } from "../src/kit/TenderKey";

let dispose: (() => void) | undefined;

afterEach(() => {
  dispose?.();
  dispose = undefined;
  document.body.replaceChildren();
});

function draw(view: () => Node): HTMLElement {
  const target = document.createElement("div");
  document.body.append(target);
  dispose = render(() => view(), target);
  return target;
}

describe("a tender key", () => {
  it("draws its choice and the amount behind it, and says when it is the one chosen", () => {
    const taps: string[] = [];
    const target = draw(() => TenderKey({ label: "Exact", amount: "245.000₫", selected: true, onClick: () => taps.push("exact") }) as Node);
    const key = target.querySelector<HTMLButtonElement>("[data-tender-key]");
    expect(key?.querySelector("[data-tender-label]")?.textContent).toBe("Exact");
    expect(key?.querySelector("[data-tender-amount]")?.textContent).toBe("245.000₫");
    expect(key?.getAttribute("aria-pressed")).toBe("true");
    expect(key?.hasAttribute("data-selected")).toBe(true);
    // Told by the tint and a check, never by a border's hue alone.
    expect(key?.className).toContain("bg-selected");
    expect(key?.querySelector("[data-check]")).not.toBeNull();
    key?.click();
    expect(taps).toEqual(["exact"]);
  });

  it("has no second line where the label is the figure, and a key that opens a pad says expanded", () => {
    const target = draw(() => TenderKey({ label: "Other amount", selected: true, expanded: true, onClick: () => undefined }) as Node);
    const key = target.querySelector<HTMLButtonElement>("[data-tender-key]");
    expect(key?.querySelector("[data-tender-amount]")).toBeNull();
    expect(key?.getAttribute("aria-expanded")).toBe("true");
    expect(key?.hasAttribute("aria-pressed")).toBe(false);
  });
});

const segments = [
  { value: "amount", label: "Amount" },
  { value: "rate", label: "%" },
  { value: "line", label: "Line", step: "chooseLine" },
] as const;

function drawControl(): { target: HTMLElement; changes: string[] } {
  const changes: string[] = [];
  const target = draw(() => {
    const [value, setValue] = createSignal<string>("amount");
    // A getter, so the signal drives the prop as the compiled JSX would.
    return SegmentedControl({
      label: "Entry",
      segments,
      get value() {
        return value();
      },
      onChange: (next) => (changes.push(next), setValue(next)),
    }) as Node;
  });
  return { target, changes };
}

function radios(target: HTMLElement): HTMLButtonElement[] {
  return [...target.querySelectorAll<HTMLButtonElement>("[role=radio]")];
}

describe("a segmented control", () => {
  it("is a named radio group with only the chosen mode checked, filled and reached by Tab", () => {
    const { target } = drawControl();
    expect(target.querySelector("[role=radiogroup]")?.getAttribute("aria-label")).toBe("Entry");
    const [first, second] = radios(target);
    expect(first?.getAttribute("aria-checked")).toBe("true");
    expect(first?.tabIndex).toBe(0);
    expect(first?.querySelector("svg")).not.toBeNull();
    expect(first?.className).toContain("bg-selected");
    expect(second?.getAttribute("aria-checked")).toBe("false");
    expect(second?.tabIndex).toBe(-1);
    expect(second?.querySelector("svg")).toBeNull();
  });

  it("chooses on a tap, and calls nothing for the mode already on", () => {
    const { target, changes } = drawControl();
    radios(target)[0]?.click();
    radios(target)[1]?.click();
    expect(changes).toEqual(["rate"]);
  });

  it("moves the choice and the focus with the arrows, wrapping at the ends", () => {
    const { target, changes } = drawControl();
    radios(target)[0]?.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowLeft", bubbles: true }));
    expect(changes).toEqual(["line"]);
    expect(document.activeElement).toBe(radios(target)[2]);
    radios(target)[2]?.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true }));
    expect(changes).toEqual(["line", "amount"]);
    expect(document.activeElement).toBe(radios(target)[0]);
  });

  it("puts a mode's step on that mode's button only", () => {
    const { target } = drawControl();
    expect(radios(target).map((radio) => radio.getAttribute("data-step"))).toEqual([null, null, "chooseLine"]);
  });
});
