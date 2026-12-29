// "Nothing here" is an answer, so it is said only once there is one. The correction queue said "no
// requests" while its read was out and beside a read that failed, and an accountant could take that
// for the truth.

import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { t } from "../src/i18n";
import { CorrectionQueue } from "../src/screens/einvoices/CorrectionQueue";
import { InvoiceList } from "../src/screens/einvoices/InvoiceList";
import { selectStore, selectTenant } from "../src/state/session";

const listCorrectionRequests = vi.fn();
const listEInvoices = vi.fn();

vi.mock("../src/api/client", async (original) => ({
  ...(await original<typeof import("../src/api/client")>()),
  api: new Proxy({}, { get: () => () => Promise.resolve([]) }),
}));
vi.mock("../src/api/einvoices", async (original) => ({
  ...(await original<typeof import("../src/api/einvoices")>()),
  listCorrectionRequests: (...args: unknown[]) => listCorrectionRequests(...args),
  listEInvoices: (...args: unknown[]) => listEInvoices(...args),
}));

const sources: Record<string, string> = import.meta.glob("../src/**/*.tsx", { query: "?raw", import: "default", eager: true });

describe("an empty list", () => {
  beforeEach(() => {
    localStorage.clear();
    selectTenant("01M22190WCY5PS7KCA7ET7H679", "Demo Pizza Vietnam");
    selectStore("01STOREAAAAAAAAAAAAAAAAAAA", "Ben Thanh");
  });
  afterEach(cleanup);

  it.each([
    { name: "of correction requests", component: CorrectionQueue, read: listCorrectionRequests, empty: "einvoices.queueEmpty" },
    { name: "of invoices", component: InvoiceList, read: listEInvoices, empty: "einvoices.listEmpty" },
  ] as const)("$name is said once it was read, not before and not beside a refusal", async ({ component, read, empty }) => {
    let answer: (rows: unknown[]) => void = () => undefined;
    read.mockReturnValue(new Promise((resolve) => (answer = resolve)));
    render(component);
    expect(screen.queryByText(t(empty))).toBeNull();
    expect(screen.getByRole("status", { name: t("common.loading") })).toBeTruthy();
    answer([]);
    expect(await screen.findByText(t(empty))).toBeTruthy();

    cleanup();
    read.mockRejectedValue(new Error("no answer"));
    render(component);
    expect((await screen.findByRole("alert")).textContent).toContain("no answer");
    expect(screen.queryByText(t(empty))).toBeNull();
    expect(screen.queryByRole("status", { name: t("common.loading") })).toBeNull();
  });

  it("does not keep one filter's requests under another's name", async () => {
    listCorrectionRequests.mockResolvedValue([]);
    render(CorrectionQueue);
    await screen.findByText(t("einvoices.queueEmpty"));
    listCorrectionRequests.mockReturnValue(new Promise(() => undefined));
    fireEvent.click(screen.getByRole("tab", { name: t("einvoices.request.APPROVED") }));
    expect(screen.queryByText(t("einvoices.queueEmpty"))).toBeNull();
  });

  it("is never what a screen makes of a read without an answer", () => {
    // `rows={read.value() ?? []}` is the mistake: the table then says it is empty.
    const guessed = Object.entries(sources)
      .filter(([, text]) => /rows=\{[^}\n]*\.value\(\)[^}\n]*\?\? \[\]/.test(text))
      .map(([path]) => path);
    expect(guessed).toEqual([]);
  });
});
