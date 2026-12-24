// A role's discount ceiling is set per currency (ADR-0303), each typed and shown as money in its own
// currency, and stored as a whole number of that currency's minor unit (ADR-0134, ADR-0135).

import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, describe, expect, it, vi } from "vitest";

import {
  type CeilingsDraft,
  ceilingInvalidMessage,
  ceilingLabel,
  ceilingSortValue,
  ceilingsDraft,
  readCeilings,
  RoleCeilingsField,
  withCurrency,
} from "../src/components/RoleCeiling";
import { setLocale } from "../src/i18n";

vi.mock("../src/api/client", () => ({ api: {}, ApiError: class ApiError extends Error {} }));

afterEach(cleanup);

const stored = {
  discount_ceilings: [
    { currency_code: "INR", amount_minor: 26145 },
    { currency_code: "VND", amount_minor: 150000 },
  ],
  discount_ceiling_minor: 100000,
};

describe("reading the ceilings", () => {
  it("reads each box with its own currency's decimals, sorted, and keeps the single figure", () => {
    setLocale("en");
    const draft: CeilingsDraft = {
      rows: [
        { currency: "VND", text: "150,000" },
        { currency: "INR", text: "261.45" },
        { currency: "JPY", text: "  " },
        { currency: "USD", text: "0" },
      ],
      fallbackMinor: 100000,
    };
    expect(readCeilings(draft)).toEqual({
      discount_ceilings: [
        { currency_code: "INR", amount_minor: 26145 },
        { currency_code: "USD", amount_minor: 0 },
        { currency_code: "VND", amount_minor: 150000 },
      ],
      discount_ceiling_minor: 100000,
    });
  });

  it("refuses a box it cannot send, naming its currency", () => {
    setLocale("en");
    const one = (currency: string, text: string) => readCeilings({ rows: [{ currency, text }], fallbackMinor: null });
    expect(one("INR", "261.456")).toEqual({ invalid: "INR" });
    expect(one("VND", "1.5")).toEqual({ invalid: "VND" });
    expect(one("INR", "-5")).toEqual({ invalid: "INR" });
    expect(ceilingInvalidMessage("INR")).toContain("INR");
  });

  it("opens a stored role as money and adds the store's currency once", () => {
    setLocale("en");
    const draft = ceilingsDraft(stored);
    expect(draft.rows).toEqual([
      { currency: "INR", text: "261.45" },
      { currency: "VND", text: "150,000" },
    ]);
    expect(withCurrency(draft, "VND")).toBe(draft);
    expect(withCurrency(draft, "JPY").rows.at(-1)).toEqual({ currency: "JPY", text: "" });
  });

  it("labels and sorts a role the way a store reads it", () => {
    setLocale("en");
    expect(ceilingLabel(stored)).toBe("261.45 INR · 150,000 VND · Any other currency: 100,000 minor units");
    expect(ceilingLabel({ discount_ceilings: [], discount_ceiling_minor: null })).toBe("Not set");
    expect(ceilingSortValue(stored, "INR")).toBe(26145);
    expect(ceilingSortValue(stored, "JPY")).toBe(100000);
    expect(ceilingSortValue({ discount_ceilings: [], discount_ceiling_minor: null }, null)).toBe(-1);
  });
});

describe("the ceilings field", () => {
  it("shows a box per currency, adds the store's, and clears the single figure", () => {
    setLocale("en");
    const [value, setValue] = createSignal<CeilingsDraft>(ceilingsDraft(stored));
    render(() => <RoleCeilingsField storeCurrency="JPY" value={value()} onChange={setValue} />);
    expect(screen.getByText("Discount ceiling (INR)")).toBeTruthy();
    expect(screen.getByText("Discount ceiling (JPY)")).toBeTruthy();
    const inr = screen.getByDisplayValue("261.45") as HTMLInputElement;
    fireEvent.input(inr, { target: { value: "300.5" } });
    expect(value().rows[0]).toEqual({ currency: "INR", text: "300.5" });
    expect(screen.getByText(/Any other currency: 100,000/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Clear" }));
    expect(value().fallbackMinor).toBeNull();
    expect(screen.queryByText(/Any other currency/)).toBeNull();
  });
});
