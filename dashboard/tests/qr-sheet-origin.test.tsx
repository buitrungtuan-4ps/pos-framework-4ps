import { cleanup, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it } from "vitest";

import { QrSheet, tableAddress } from "../src/screens/floor/QrSheet";

afterEach(cleanup);

// ADR-0283 decision 1: when the cloud serves the guest page on a host of its own, the sheet prints
// each table's address on that host; otherwise on this console's origin, as before.
describe("the table QR sheet's address", () => {
  const tokens = [{ table_id: "01J0000000000000000000TBL1", label: "T1", token: "fake-token" }];

  it("uses the guest page's own origin when the cloud names one", () => {
    render(() => <QrSheet tokens={tokens} origin="https://order.example.com" />);
    expect(screen.getByText("https://order.example.com/qr/#t=fake-token")).toBeTruthy();
  });

  // ADR-0330: the store's own address, which the cloud names, comes before the token.
  it("prints the store's guest address when the cloud names one", () => {
    render(() => <QrSheet tokens={tokens} origin="https://order.example.com" path="/qr/s/T.S.sig/" />);
    expect(screen.getByText("https://order.example.com/qr/s/T.S.sig/#t=fake-token")).toBeTruthy();
    expect(screen.queryByText(/old QR code/)).toBeNull();
  });

  // ADR-0332 decision 4: tables whose old code a guest opened lately are named, to print again.
  it("names the tables that still have an old code", () => {
    const rows = [
      ...tokens,
      { table_id: "01J0000000000000000000TBL2", label: "T2", token: "t2", old_address_seen_time: "2026-12-20T10:00:00Z" },
    ];
    render(() => <QrSheet tokens={rows} />);
    expect(screen.getByRole("status").textContent).toContain("old QR code: T2.");
  });

  it("falls back to this console's origin", () => {
    render(() => <QrSheet tokens={tokens} />);
    expect(screen.getByText(tableAddress(window.location.origin, "fake-token"))).toBeTruthy();
  });
});
