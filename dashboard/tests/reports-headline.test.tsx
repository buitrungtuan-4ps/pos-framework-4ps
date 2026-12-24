// The four figures at the top of Reports (UX Phase 2): Doanh thu, Số hóa đơn, TB/hóa đơn and Thuế
// over the window, each with the period just before it, and the tabs under them.

import { cleanup, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { setLocale } from "../src/i18n";
import { change, headline, previousWindow, shownWindow } from "../src/lib/report-headline";
import { Reports } from "../src/screens/Reports";
import { formatAmount } from "../src/state/money";
import { selectStore, selectTenant, setActingAdmin } from "../src/state/session";

const day = (business_date: string, bills: number, net: number, tax: number) => ({
  business_date,
  bills,
  net,
  tax,
  currency_code: "VND",
  gross: net,
  reductions: 0,
  service_charge: 0,
  by_item: {},
  by_fee: {},
});

describe("the figures", () => {
  it("sum the days, and the average bill rounds half up", () => {
    expect(headline([day("2026-11-01", 2, 300_001, 24_000), day("2026-11-02", 1, 100_000, 8_000)])).toEqual({
      revenue: 400_001,
      bills: 3,
      average: 133_334,
      tax: 32_000,
      currency: "VND",
    });
    expect(headline([]).average).toBeNull();
  });

  it("compare with the period of the same length just before", () => {
    expect(previousWindow({ from: "2026-11-08", to: "2026-11-14" })).toEqual({ from: "2026-11-01", to: "2026-11-07" });
    expect(previousWindow({ from: "2026-03-01", to: "2026-03-01" })).toEqual({ from: "2026-02-28", to: "2026-02-28" });
    expect(previousWindow({ from: "2026-11-14", to: "2026-11-08" })).toBeNull();
    // A blank end of the window is the read's own first or last day.
    expect(shownWindow("", "", [day("2026-11-03", 1, 1, 0), day("2026-11-01", 1, 1, 0)])).toEqual({ from: "2026-11-01", to: "2026-11-03" });
    expect(shownWindow("", "", [])).toBeNull();
  });

  it("say the change as a signed whole percent", () => {
    expect(change(112, 100)).toBe("+12%");
    expect(change(95, 100)).toBe("−5%");
    expect(change(100, 100)).toBe("0%");
    expect(change(100, 0)).toBeNull();
    expect(change(null, 100)).toBeNull();
  });
});

const dailyRevenue = vi.fn();

vi.mock("../src/api/client", () => ({
  api: {
    dailyRevenue: (...args: unknown[]) => dailyRevenue(...args),
    xzReport: () => new Promise(() => undefined),
    deliveryReconciliation: () => new Promise(() => undefined),
  },
  ApiError: class ApiError extends Error {},
}));

describe("Reports", () => {
  beforeEach(() => {
    setLocale("vi");
    selectTenant("01M22190WCY5PS7KCA7ET7H679", "Chuỗi (demo)");
    selectStore("01STOREAAAAAAAAAAAAAAAAAAA", "Bến Thành (demo)");
    setActingAdmin({ id: "01ADMINAAAAAAAAAAAAAAAAAAA", email: "a@example.test", name: "A", role: "owner", status: "active" });
    dailyRevenue.mockImplementation((_tenant: string, _store: string, window: { from?: string }) =>
      Promise.resolve(
        window.from === "2026-10-30"
          ? [day("2026-10-30", 2, 200_000, 16_000), day("2026-10-31", 2, 200_000, 16_000)]
          : [day("2026-11-01", 3, 330_000, 26_400), day("2026-11-02", 1, 110_000, 8_800)],
      ),
    );
  });
  afterEach(() => {
    cleanup();
    setActingAdmin(null);
  });

  it("leads with four figures and the previous period, then the tabs", async () => {
    render(() => <Reports />);
    await waitFor(() => expect(screen.getAllByTestId("report-figure")).toHaveLength(4));
    const figures = () => screen.getAllByTestId("report-figure").map((figure) => figure.textContent ?? "");
    await waitFor(() => expect(figures()[0]).toContain("Kỳ trước"));
    expect(figures()[0]).toContain("Doanh thu");
    expect(figures()[0]).toContain(formatAmount({ amount_minor: 440_000, currency_code: "VND" }));
    expect(figures()[0]).toContain("(+10%)");
    expect(figures()[1]).toContain("Số hóa đơn");
    expect(figures()[2]).toContain(formatAmount({ amount_minor: 110_000, currency_code: "VND" }));
    expect(figures()[3]).toContain("Thuế");
    expect(screen.getAllByRole("tab").map((tab) => tab.textContent)).toEqual([
      "Doanh thu",
      "Món bán chạy",
      "Két/ca (X/Z)",
      "App giao hàng",
    ]);
    // The events chart is on Store activity now, under Kỹ thuật.
    expect(screen.queryByText("Hoạt động")).toBeNull();
  });
});
