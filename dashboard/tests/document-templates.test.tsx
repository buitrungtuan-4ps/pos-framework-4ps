// The console's editor for `receipt.document_templates` (ADR-0297 decision 2): the shape and faults
// follow the register's rules, someone without `console.print_templates.manage` sees the templates
// read-only with what is missing, and a kitchen ticket's binding offers the templates written.
// Fake configuration only.

import { cleanup, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";

import en from "../src/i18n/en.json";
import {
  namedFault,
  newTemplate,
  type NamedTemplate,
  templateIdsFor,
  toValue,
} from "../src/lib/document-templates";
import { newBinding, withPair } from "../src/lib/print-bindings";
import { DocumentTemplatesEditor } from "../src/screens/settings/receipt/DocumentTemplatesEditor";
import { setActingAdmin } from "../src/state/session";

const messages = en as Record<string, string>;
const TENANT = "01M22190WCY5PS7KCA7ET7H679";

vi.mock("../src/api/client", () => ({
  api: {
    getTranslations: () => Promise.resolve({ value: { "ticket.footer.call_pass": { en: "CALL THE PASS" } } }),
    listSettingValues: () => Promise.resolve([]),
  },
}));

afterEach(() => {
  cleanup();
  setActingAdmin(null);
});

const kitchen: NamedTemplate = newTemplate([]);

describe("named templates as data", () => {
  it("starts a template as a kitchen ticket's with no lines, under an id not yet taken", () => {
    expect(kitchen).toEqual({ template_id: "template_1", document_kind: "PRINT_DOCUMENT_KIND_KITCHEN_TICKET" });
    expect(newTemplate([kitchen]).template_id).toBe("template_2");
  });

  it("finds a bad id, a repeated id, too many lines and a blank one before any write", () => {
    expect(namedFault([{ ...kitchen, template_id: "Big Ticket" }])).toEqual({ kind: "bad_id", id: "Big Ticket" });
    expect(namedFault([kitchen, kitchen])).toEqual({ kind: "twice", id: "template_1" });
    expect(namedFault([{ ...kitchen, header_keys: ["a", "b", "c", "d", "e"] }])).toEqual({
      kind: "too_many_keys",
      id: "template_1",
    });
    expect(namedFault([{ ...kitchen, footer_keys: [" "] }])).toEqual({ kind: "blank_key", id: "template_1" });
    expect(namedFault([{ ...kitchen, footer_keys: ["ticket.footer.call_pass"] }])).toBeNull();
  });

  it("offers a binding the ids written for its document, at any scope, each once", () => {
    const written = [
      { setting_key: "receipt.document_templates", value: [kitchen, { ...kitchen, template_id: "bar" }] },
      { setting_key: "receipt.document_templates", value: [kitchen] },
      { setting_key: "receipt.templates", value: {} },
    ];
    expect(templateIdsFor(written, "PRINT_DOCUMENT_KIND_KITCHEN_TICKET")).toEqual(["bar", "template_1"]);
    expect(templateIdsFor(written, "PRINT_DOCUMENT_KIND_RECEIPT")).toEqual([]);
  });

  it("drops a binding's template when its document changes", () => {
    const named = { ...newBinding([]), template_id: "bar" };
    expect(withPair(named, "sales.order_line.fired|PRINT_DOCUMENT_KIND_KITCHEN_TICKET")).toHaveProperty("template_id", "bar");
    expect(withPair(named, "billing.check.printed|PRINT_DOCUMENT_KIND_PRE_BILL")).not.toHaveProperty("template_id");
  });
});

describe("the named templates editor", () => {
  it("shows Ops the templates read-only and names what is missing", () => {
    setActingAdmin({ id: "01J0000000000000000000AD03", email: "p@example.test", name: "P", role: "ops", status: "active" });
    render(() => (
      <DocumentTemplatesEditor tenantId={TENANT} value={toValue([kitchen])} disabled={false} onChange={() => {}} />
    ));
    expect(screen.getByText(/console.print_templates.manage|Author the named templates/)).toBeTruthy();
    expect(screen.getByRole("button", { name: messages["settings.namedTemplates.add"] })).toHaveProperty("disabled", true);
  });

  it("lets an admin add a template", () => {
    setActingAdmin({ id: "01J0000000000000000000AD04", email: "a@example.test", name: "A", role: "admin", status: "active" });
    const onChange = vi.fn();
    render(() => <DocumentTemplatesEditor tenantId={TENANT} value={[]} disabled={false} onChange={onChange} />);
    screen.getByRole("button", { name: messages["settings.namedTemplates.add"] }).click();
    expect(onChange).toHaveBeenCalledWith([kitchen]);
  });
});
