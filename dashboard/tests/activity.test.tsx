// Store activity (UX Phase 2, under Kỹ thuật): the events per trading day that used to lead Reports.

import { cleanup, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";

import { setLocale, t } from "../src/i18n";
import { Activity } from "../src/screens/Activity";
import { selectStore, selectTenant } from "../src/state/session";

vi.mock("../src/api/client", () => ({
  api: {
    dailyRollups: () =>
      Promise.resolve([
        {
          business_date: "2026-11-02",
          total_events: 42,
          by_type: { "sales.order_line.added": 30, "billing.bill.settled": 12 },
        },
      ]),
    exportRollupsCsv: vi.fn(),
  },
  ApiError: class ApiError extends Error {},
}));

afterEach(cleanup);

describe("Activity", () => {
  it("draws its title", () => {
    render(() => <Activity />);
    expect(screen.getByRole("heading", { name: t("nav.activity") })).toBeTruthy();
  });

  it("lists each day's events and their commonest kinds for the chosen store", async () => {
    setLocale("en");
    selectTenant("01M22190WCY5PS7KCA7ET7H679", "Chain (demo)");
    selectStore("01STOREAAAAAAAAAAAAAAAAAAA", "Bến Thành (demo)");
    render(() => <Activity />);
    expect(await screen.findByText("2026-11-02")).toBeTruthy();
    expect(screen.getByText("sales.order_line.added 30, billing.bill.settled 12")).toBeTruthy();
    expect(screen.getByRole("img", { name: t("reports.activityChart") })).toBeTruthy();
    selectStore("", "");
  });
});
