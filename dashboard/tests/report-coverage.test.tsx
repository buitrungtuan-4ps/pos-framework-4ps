// A report says how complete it is (ADR-0385 decision 6): a figure that misses a store is never shown as if it
// were whole, and neither is one whose coverage could not be read.

import { cleanup, render, screen } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Coverage } from "../src/api/report-coverage";
import { LOCALES, setLocale, t } from "../src/i18n";
import { formatInstant } from "../src/lib/format";
import { ReportCoverage } from "../src/screens/reports/ReportCoverage";
import { selectStore, selectTenant } from "../src/state/session";

const reportCoverage = vi.hoisted(() => vi.fn());
vi.mock("../src/api/report-coverage", () => ({ reportCoverage }));

const UNTIL = Date.parse("2026-11-10T07:32:00Z");
const whole: Coverage = {
  complete: true,
  reported_until_ms: UNTIL,
  stores: 1000,
  not_started: 0,
  not_whole_total: 0,
  not_whole: [],
};
const shown = () => screen.getByTestId("report-coverage").textContent ?? "";

beforeEach(() => {
  selectTenant("01M22190WCY5PS7KCA7ET7H679", "Chain (demo)");
  selectStore("01STOREAAAAAAAAAAAAAAAAAAA", "Bến Thành (demo)");
});
afterEach(() => {
  cleanup();
  selectStore("", "");
  setLocale("en");
});

describe("how complete a report is", () => {
  it.each(LOCALES)("names each store that is not whole and why, in %s", async (locale) => {
    setLocale(locale);
    reportCoverage.mockResolvedValue({
      ...whole,
      complete: false,
      not_whole_total: 102,
      not_whole: ["BEHIND", "OFFLINE", "COUNTING", "EVENTS_MISSING", "FIGURES_DIFFER"].map((reason, at) => ({
        store_id: String(at),
        name: `Store ${String(at)}`,
        reason,
        reported_until_ms: null,
        last_seen_at_ms: UNTIL,
      })),
    });
    render(() => <ReportCoverage of="chain" />);
    const count = { count: "102", stores: (1000).toLocaleString(locale) };
    expect(await screen.findByText(t("reports.notCompleteChain", count))).toBeTruthy();
    expect(shown()).toContain(`Store 1: ${t("reports.notWhole.offline")}`);
    expect(shown()).toContain(`Store 4: ${t("reports.notWhole.figuresDiffer")}`);
    expect(shown()).toContain(t("reports.notWholeMore", { count: "97" }));
    expect(shown()).not.toContain(t("reports.completeUntil", { when: formatInstant(UNTIL) }));
  });

  it("says up to when the stores have reported", async () => {
    reportCoverage.mockResolvedValue(whole);
    render(() => <ReportCoverage of="store" window={() => ({ to: "2026-11-09" })} />);
    expect(await screen.findByText(t("reports.completeUntil", { when: formatInstant(UNTIL) }))).toBeTruthy();
    expect(reportCoverage).toHaveBeenCalledWith("01M22190WCY5PS7KCA7ET7H679", "01STOREAAAAAAAAAAAAAAAAAAA", {
      to: "2026-11-09",
    });
  });

  it("says that it could not be read", async () => {
    reportCoverage.mockRejectedValue(new Error("down"));
    render(() => <ReportCoverage of="chain" />);
    expect(await screen.findByText(t("reports.coverageUnread"))).toBeTruthy();
  });
});
