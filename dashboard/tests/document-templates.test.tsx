// The console's editor for `receipt.document_templates` (ADR-0297 decision 2): the shape and faults
// follow the register's rules, someone without `console.print_templates.manage` sees the templates
// read-only with every field disabled and what is missing, a template a binding still names is warned
// of when it is removed or renamed, and a kitchen ticket's binding offers the templates written.
// Fake configuration only.

import { cleanup, render, screen } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { Json } from "../src/api/types";
import en from "../src/i18n/en.json";
import {
  boundTemplateIds,
  DOCUMENT_TEMPLATES_BYTES_MAX,
  namedFault,
  newTemplate,
  type NamedTemplate,
  stillNamed,
  templateIdsFor,
  toValue,
} from "../src/lib/document-templates";
import { newBinding, withPair } from "../src/lib/print-bindings";
import { DocumentTemplatesEditor } from "../src/screens/settings/receipt/DocumentTemplatesEditor";
import { setActingAdmin } from "../src/state/session";

const messages = en as Record<string, string>;
const TENANT = "01M22190WCY5PS7KCA7ET7H679";

/** The setting values the editor reads: a kitchen ticket binding that names `template_1`. */
const written = vi.hoisted(() => [
  {
    setting_key: "receipt.print_bindings",
    value: [{ binding_id: "big", document_kind: "PRINT_DOCUMENT_KIND_KITCHEN_TICKET", template_id: "template_1" }],
  },
]);

vi.mock("../src/api/client", () => ({
  api: {
    getTranslations: () => Promise.resolve({ value: { "ticket.footer.call_pass": { en: "CALL THE PASS" } } }),
    listSettingValues: () => Promise.resolve(written),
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

  it("finds a value over the register's byte limit before any write", () => {
    const long = Array.from({ length: 4 }, () => "k".repeat(1100));
    const many = Array.from({ length: 4 }, (_, index) => ({
      ...kitchen,
      template_id: `t_${index}`,
      header_keys: long,
      footer_keys: long,
    }));
    expect(namedFault(many)).toEqual({ kind: "too_large", max: DOCUMENT_TEMPLATES_BYTES_MAX });
    expect(namedFault(many.slice(0, 1))).toBeNull();
  });

  it("names the ids a binding still names that were removed or renamed", () => {
    const bound = boundTemplateIds([
      ...written,
      { setting_key: "receipt.print_bindings", value: [{ binding_id: "plain" }] },
      { setting_key: "receipt.templates", value: {} },
    ]);
    expect([...bound]).toEqual(["template_1"]);
    const bar = { ...kitchen, template_id: "bar" };
    expect(stillNamed([kitchen, bar], [bar], bound)).toEqual(["template_1"]);
    expect(stillNamed([kitchen], [{ ...kitchen, template_id: "renamed" }], bound)).toEqual(["template_1"]);
    expect(stillNamed([kitchen], [kitchen], bound)).toEqual([]);
    expect(stillNamed([bar], [], bound)).toEqual([]);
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
    const { container } = render(() => (
      <DocumentTemplatesEditor tenantId={TENANT} value={toValue([kitchen])} disabled={false} onChange={() => {}} />
    ));
    expect(screen.getByText(/console.print_templates.manage|Author the named templates/)).toBeTruthy();
    expect(screen.getByRole("button", { name: messages["settings.namedTemplates.add"] })).toHaveProperty("disabled", true);
    expect(container.querySelector("input")).toHaveProperty("disabled", true);
  });

  it("disables a read-only template's id and its lines", () => {
    setActingAdmin({ id: "01J0000000000000000000AD05", email: "v@example.test", name: "V", role: "admin", status: "active" });
    const lined = { ...kitchen, header_keys: ["ticket.footer.call_pass"], footer_keys: ["ticket.footer.call_pass"] };
    const { container } = render(() => (
      <DocumentTemplatesEditor tenantId={TENANT} value={toValue([lined])} disabled={true} onChange={() => {}} />
    ));
    const fields = [...container.querySelectorAll("input")];
    expect(fields).toHaveLength(3);
    for (const field of fields) expect(field).toHaveProperty("disabled", true);
  });

  it("warns when a template a binding names is removed", async () => {
    setActingAdmin({ id: "01J0000000000000000000AD06", email: "w@example.test", name: "W", role: "admin", status: "active" });
    const [value, setValue] = createSignal<Json>(toValue([kitchen]));
    render(() => <DocumentTemplatesEditor tenantId={TENANT} value={value()} disabled={false} onChange={setValue} />);
    expect(screen.queryByRole("status")).toBeNull();
    screen.getByRole("button", { name: messages["settings.namedTemplates.remove"] }).click();
    expect(await screen.findByRole("status")).toHaveProperty(
      "textContent",
      messages["settings.namedTemplates.stillNamed"]?.replace("{ids}", "template_1"),
    );
  });

  it("lets an admin add a template", () => {
    setActingAdmin({ id: "01J0000000000000000000AD04", email: "a@example.test", name: "A", role: "admin", status: "active" });
    const onChange = vi.fn();
    render(() => <DocumentTemplatesEditor tenantId={TENANT} value={[]} disabled={false} onChange={onChange} />);
    screen.getByRole("button", { name: messages["settings.namedTemplates.add"] }).click();
    expect(onChange).toHaveBeenCalledWith([kitchen]);
  });
});
