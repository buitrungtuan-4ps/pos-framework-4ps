// The console's editor for `receipt.print_bindings` (ADR-0297): the pairs, targets and faults
// follow the register's rules, and someone without `console.print_bindings.manage` sees the rows
// read-only with what is missing. Fake configuration only.

import { cleanup, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";

import en from "../src/i18n/en.json";
import {
  bindingsFault,
  newBinding,
  type PrintBinding,
  targetsOf,
  toValue,
  withPair,
  withTarget,
} from "../src/lib/print-bindings";
import { PrintBindingsEditor } from "../src/screens/settings/receipt/PrintBindingsEditor";
import { setActingAdmin } from "../src/state/session";

const messages = en as Record<string, string>;
const TENANT = "01M22190WCY5PS7KCA7ET7H679";

vi.mock("../src/api/client", () => ({
  api: {
    listStations: () => Promise.resolve([]),
    listStoreDevices: () => Promise.resolve([]),
    listSettingValues: () => Promise.resolve([]),
  },
}));

afterEach(() => {
  cleanup();
  setActingAdmin(null);
});

const tickets: PrintBinding = newBinding([]);

describe("print bindings as data", () => {
  it("starts a binding as one kitchen ticket per line at each line's station", () => {
    expect(tickets).toEqual({
      binding_id: "binding_1",
      when: "sales.order_line.fired",
      document_kind: "PRINT_DOCUMENT_KIND_KITCHEN_TICKET",
      target: "PRINT_TARGET_LINE_STATION",
      copies: 1,
    });
    expect(newBinding([tickets]).binding_id).toBe("binding_2");
  });

  it("never offers a station for guest paper, and moves a target the new pair does not take", () => {
    const receipt = withPair(tickets, "billing.bill.settled|PRINT_DOCUMENT_KIND_RECEIPT");
    expect(targetsOf(receipt)).toEqual(["PRINT_TARGET_TILL", "PRINT_TARGET_PRINTER"]);
    expect(receipt.target).toBe("PRINT_TARGET_TILL");
    const atPrinter = { ...withTarget(tickets, "PRINT_TARGET_PRINTER"), device_id: "01J0000000000000000000PR01" };
    expect(withTarget(atPrinter, "PRINT_TARGET_LINE_STATION")).not.toHaveProperty("device_id");
  });

  it("finds too many copies, a silenced receipt and a missing printer before any write", () => {
    expect(bindingsFault([{ ...tickets, copies: 6 }])).toEqual({ kind: "copies", id: "binding_1" });
    const receipt = withPair(tickets, "billing.bill.settled|PRINT_DOCUMENT_KIND_RECEIPT");
    expect(bindingsFault([{ ...receipt, copies: 0 }])).toEqual({ kind: "switched", id: "binding_1" });
    expect(bindingsFault([{ ...tickets, copies: 0 }])).toBeNull();
    expect(bindingsFault([withTarget(tickets, "PRINT_TARGET_PRINTER")])).toEqual({ kind: "needs_place", id: "binding_1" });
  });
});

describe("the print bindings editor", () => {
  it("shows someone without the permission the rows read-only and names what is missing", () => {
    setActingAdmin({ id: "01J0000000000000000000AD01", email: "v@example.test", name: "V", role: "viewer", status: "active" });
    render(() => (
      <PrintBindingsEditor tenantId={TENANT} storeId={null} value={toValue([tickets])} disabled={false} onChange={() => {}} />
    ));
    expect(screen.getByText(/console.print_bindings.manage|Choose which act prints/)).toBeTruthy();
    expect(screen.getByRole("button", { name: messages["settings.printBindings.add"] })).toHaveProperty("disabled", true);
  });

  it("lets a publisher add a binding", () => {
    setActingAdmin({ id: "01J0000000000000000000AD02", email: "o@example.test", name: "O", role: "ops", status: "active" });
    const onChange = vi.fn();
    render(() => <PrintBindingsEditor tenantId={TENANT} storeId={null} value={[]} disabled={false} onChange={onChange} />);
    screen.getByRole("button", { name: messages["settings.printBindings.add"] }).click();
    expect(onChange).toHaveBeenCalledWith([tickets]);
  });
});
