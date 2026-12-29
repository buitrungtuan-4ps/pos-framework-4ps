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
  });

  it("falls back to this console's origin", () => {
    render(() => <QrSheet tokens={tokens} />);
    expect(screen.getByText(tableAddress(window.location.origin, "fake-token"))).toBeTruthy();
  });
});
