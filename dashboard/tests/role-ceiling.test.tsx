// A role's discount ceiling is typed and shown as money in the top-bar store's currency, and stored
// as it always was: a whole number of the currency's minor unit (ADR-0134, ADR-0135).

import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, describe, expect, it, vi } from "vitest";

import {
  type CeilingDraft,
  ceilingInvalidMessage,
  ceilingLabel,
  readCeiling,
  RoleCeilingField,
} from "../src/components/RoleCeiling";
import { setLocale } from "../src/i18n";

vi.mock("../src/api/client", () => ({ api: {}, ApiError: class ApiError extends Error {} }));

afterEach(cleanup);

describe("reading the ceiling box", () => {
  it("reads an amount with the currency's own decimals, and refuses one it cannot send", () => {
    setLocale("en");
    expect(readCeiling("261.45", "INR")).toEqual({ minor: 26145 });
    expect(readCeiling("150,000", "VND")).toEqual({ minor: 150000 });
    expect(readCeiling("261.456", "INR")).toEqual({ invalid: true });
    expect(readCeiling("1.5", "VND")).toEqual({ invalid: true });
    expect(readCeiling("-5", "INR")).toEqual({ invalid: true });
  });

  it("keeps an empty box apart from a typed zero, and falls back to minor units", () => {
    setLocale("en");
    expect(readCeiling("  ", "INR")).toEqual({ minor: null });
    expect(readCeiling("0", "INR")).toEqual({ minor: 0 });
    expect(readCeiling("500", null)).toEqual({ minor: 500 });
    expect(readCeiling("5.00", null)).toEqual({ invalid: true });
  });

  it("names the ceiling in the role table as money, or in minor units before the currency is known", () => {
    setLocale("en");
    expect(ceilingLabel(26145, "INR")).toBe("261.45 INR");
    expect(ceilingLabel(150000, "VND")).toBe("150,000 VND");
    expect(ceilingLabel(26145, null)).toBe("26,145 minor units");
    expect(ceilingLabel(null, "INR")).toBe("Not set");
    expect(ceilingInvalidMessage("INR")).toContain("INR");
  });
});

describe("the ceiling field", () => {
  it("shows the stored minor units as money and sends what is typed back as minor units", () => {
    setLocale("en");
    const sent: CeilingDraft[] = [];
    const [value, setValue] = createSignal<CeilingDraft>({ minor: 26145 });
    render(() => (
      <RoleCeilingField
        currency="INR"
        value={value()}
        onChange={(draft) => {
          sent.push(draft);
          setValue(draft);
        }}
      />
    ));
    expect(screen.getByText("Discount ceiling (INR)")).toBeTruthy();
    const input = screen.getByRole("textbox") as HTMLInputElement;
    expect(input.value).toBe("261.45");
    fireEvent.input(input, { target: { value: "300.5" } });
    expect(sent.at(-1)).toEqual({ minor: 30050 });
    expect(input.value).toBe("300.5");
    // Another role opened: its figure replaces what was typed.
    setValue({ minor: 1000 });
    expect(input.value).toBe("10.00");
  });

  it("reads a figure typed before the currency was known again once it is", () => {
    setLocale("en");
    const sent: CeilingDraft[] = [];
    const [currency, setCurrency] = createSignal<string | null>(null);
    render(() => (
      <RoleCeilingField currency={currency()} value={{ minor: null }} onChange={(draft) => sent.push(draft)} />
    ));
    expect(screen.getByText("Discount ceiling")).toBeTruthy();
    fireEvent.input(screen.getByRole("textbox"), { target: { value: "261.45" } });
    expect(sent.at(-1)).toEqual({ invalid: true });
    setCurrency("INR");
    expect(sent.at(-1)).toEqual({ minor: 26145 });
  });
});
