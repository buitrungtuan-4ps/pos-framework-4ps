import { describe, expect, it } from "vitest";

import { correctionOf, numberPending, numberTaken, numberText, stateTone } from "../src/screens/einvoices/InvoiceList";

describe("the invoice list's submission badge", () => {
  it("reads submitted as done, refused as a fault, and the rest as waiting", () => {
    expect(stateTone("SUBMITTED")).toBe("active");
    expect(stateTone("REJECTED")).toBe("danger");
    expect(stateTone("PENDING")).toBe("neutral");
    expect(stateTone("RETRYING")).toBe("neutral");
  });
});

describe("the invoice list's number", () => {
  it("shows a store's number as it is, and a vendor-numbered invoice's placeholder as pending (ADR-0251)", () => {
    expect(numberText("1C26MAA/00000042")).toBe("1C26MAA/00000042");
    expect(numberPending("1C26MAA/00000042")).toBe(false);
    expect(numberPending("PENDING/01KCCCCCCCCCCCCCCCCCCCCCCC")).toBe(true);
    expect(numberText("PENDING/01KCCCCCCCCCCCCCCCCCCCCCCC")).not.toContain("PENDING/");
  });

  it("shows a number another invoice holds as that number, already used", () => {
    const taken = "TAKEN/1C26MAA/00000042/01KCCCCCCCCCCCCCCCCCCCCCCC";
    expect(numberTaken(taken)).toBe("1C26MAA/00000042");
    expect(numberText(taken)).toContain("1C26MAA/00000042");
    expect(numberText(taken)).not.toContain("TAKEN/");
    expect(numberTaken("1C26MAA/00000042")).toBe("");
  });
});

describe("a correction as it is asked", () => {
  it("records a lowered amount below zero, a raised one above it, and a replacement as its total", () => {
    expect(correctionOf("LOWER", 50_000)).toEqual({ kind: "ADJUSTMENT", totalMinor: -50_000 });
    expect(correctionOf("RAISE", 50_000)).toEqual({ kind: "ADJUSTMENT", totalMinor: 50_000 });
    expect(correctionOf("REPLACE", 0)).toEqual({ kind: "REPLACEMENT", totalMinor: 0 });
  });
});
