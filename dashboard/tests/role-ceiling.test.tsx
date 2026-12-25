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
  emptiedWithFallback,
  readCeilings,
  RoleCeilingsField,
  rowText,
  withCurrency,
} from "../src/components/RoleCeiling";
import { setLocale } from "../src/i18n";
import { rememberCurrencies } from "../src/state/money";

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
        { currency: "VND", stored: null, typed: "150,000" },
        { currency: "INR", stored: null, typed: "261.45" },
        { currency: "JPY", stored: null, typed: "  " },
        { currency: "USD", stored: null, typed: "0" },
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
    const one = (currency: string, typed: string) =>
      readCeilings({ rows: [{ currency, stored: null, typed }], fallbackMinor: null });
    expect(one("INR", "261.456")).toMatchObject({ refused: ceilingInvalidMessage("INR") });
    expect(one("VND", "1.5")).toMatchObject({ refused: ceilingInvalidMessage("VND") });
    expect(one("INR", "-5")).toMatchObject({ refused: ceilingInvalidMessage("INR") });
    expect(ceilingInvalidMessage("INR")).toContain("INR");
  });

  it("opens a stored role as money and adds the store's currency once", () => {
    setLocale("en");
    const draft = ceilingsDraft(stored);
    expect(draft.rows.map(rowText)).toEqual(["261.45", "150,000"]);
    expect(withCurrency(draft, "VND")).toBe(draft);
    expect(withCurrency(draft, "JPY").rows.at(-1)).toEqual({ currency: "JPY", stored: null, typed: null });
  });

  it("sends an untouched stored amount as stored, and draws it again once its currency is known", () => {
    setLocale("en");
    // SGD is in no compiled-in fallback table: before the country list loads it reads as 0 decimals.
    const draft = ceilingsDraft({
      discount_ceilings: [{ currency_code: "SGD", amount_minor: 2550 }],
      discount_ceiling_minor: null,
    });
    const before = rowText(draft.rows[0]!);
    rememberCurrencies([{ code: "SG", currency_code: "SGD", currency_exponent: 2 }] as never);
    expect(rowText(draft.rows[0]!)).toBe("25.50");
    expect(before).not.toBe("25.50");
    // Not re-read from the text drawn before: still 2550, not 255000.
    expect(readCeilings(draft)).toEqual({
      discount_ceilings: [{ currency_code: "SGD", amount_minor: 2550 }],
      discount_ceiling_minor: null,
    });
  });

  it("warns once before emptying a stored box while the single figure stands behind it", () => {
    setLocale("en");
    const draft: CeilingsDraft = {
      ...ceilingsDraft(stored),
      rows: ceilingsDraft(stored).rows.map((row) => (row.currency === "INR" ? { ...row, typed: "" } : row)),
    };
    expect(emptiedWithFallback(draft)).toEqual(["INR"]);
    const first = readCeilings(draft);
    if (!("refused" in first)) {
      throw new Error("expected a warning");
    }
    expect(first.refused).toContain("INR");
    expect(first.refused).toContain("100,000");
    expect(first.refused).toContain("Type 0");
    expect(readCeilings(first.draft)).toEqual({
      discount_ceilings: [{ currency_code: "VND", amount_minor: 150000 }],
      discount_ceiling_minor: 100000,
    });
    // With no single figure, an emptied box is simply no ceiling there, and nothing is asked.
    expect(emptiedWithFallback({ ...draft, fallbackMinor: null })).toEqual([]);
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
    expect(value().rows[0]).toEqual({ currency: "INR", stored: 26145, typed: "300.5" });
    expect(screen.getByText(/Any other currency: 100,000/)).toBeTruthy();
    // An empty box says it uses the single figure, which stands behind it.
    expect(screen.getAllByPlaceholderText("empty uses Any other currency: 100,000").length).toBeGreaterThan(0);
    fireEvent.click(screen.getByRole("button", { name: "Clear" }));
    expect(value().fallbackMinor).toBeNull();
    expect(screen.queryByText(/Any other currency: 100,000/)).toBeNull();
    expect(screen.getAllByPlaceholderText("empty: a manager for every discount").length).toBeGreaterThan(0);
  });
});
