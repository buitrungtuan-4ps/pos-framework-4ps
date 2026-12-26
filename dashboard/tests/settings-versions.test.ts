// The settings history by version (UI standard v2 step 4.4): what a config version changed in the
// settings, who most likely saved each value, and the audit log's window for the version.

import { describe, expect, it } from "vitest";

import type { SettingDefinition } from "../src/api/schemas";
import type { SettingChange } from "../src/lib/settings-history";
import { auditHref, auditWindow, authorOf, versionChanges } from "../src/lib/settings-versions";

const STORE = "01KSTOREQ1QQQQQQQQQQQQQQQQ";
const OTHER = "01KSTOREQ2QQQQQQQQQQQQQQQQ";
const TENANT = "01KTENANTTTTTTTTTTTTTTTTTT";

const CATALOGUE = [
  { setting_key: "shift.blind_close", node: "shift", field: "blind_close" },
  { setting_key: "billing.card_confirm_approval", node: "billing", field: "card_confirm_approval" },
  { setting_key: "qr.max_items", node: "qr", field: "max_items" },
] as SettingDefinition[];

function write(id: string, atMs: number, key: string, after: SettingChange["after"], scope = "SETTING_SCOPE_TENANT", scopeId = TENANT): SettingChange {
  return { id, atMs, actorEmail: `${id}@example.test`, key, scope, scopeId, before: undefined, after };
}

describe("versionChanges", () => {
  it("lists each setting whose value differs between the two documents, in the register's order", () => {
    const before = { shift: { blind_close: false }, billing: { card_confirm_approval: "CARD_CONFIRM_APPROVAL_MANAGER" } };
    const after = { shift: { blind_close: true }, billing: { card_confirm_approval: "CARD_CONFIRM_APPROVAL_MANAGER" }, qr: { max_items: 20 } };
    expect(versionChanges(CATALOGUE, before, after)).toEqual([
      { key: "shift.blind_close", before: false, after: true },
      { key: "qr.max_items", before: undefined, after: 20 },
    ]);
  });

  it("reads a store's first version against nothing", () => {
    expect(versionChanges(CATALOGUE, null, { shift: { blind_close: true } })).toEqual([
      { key: "shift.blind_close", before: undefined, after: true },
    ]);
  });

  it("finds no setting change in a version that changed another part", () => {
    const document = { shift: { blind_close: true }, menu: { items: [] } };
    expect(versionChanges(CATALOGUE, document, { ...document, menu: { items: [1] } })).toEqual([]);
  });
});

describe("authorOf", () => {
  const change = { key: "shift.blind_close", before: false, after: true };

  it("is the latest write of that value before the next version, audited after its own version", () => {
    const writes = [write("early", 10, "shift.blind_close", true), write("late", 20, "shift.blind_close", true)];
    expect(authorOf(writes, change, 25, STORE)?.id).toBe("late");
    expect(authorOf(writes, change, 20, STORE)?.id).toBe("early");
    expect(authorOf(writes, change, undefined, STORE)?.id).toBe("late");
  });

  it("skips a later write, another value, another setting and another store's write", () => {
    const writes = [
      write("right", 5, "shift.blind_close", true),
      write("after", 30, "shift.blind_close", true),
      write("value", 6, "shift.blind_close", false),
      write("setting", 7, "qr.max_items", true),
      write("elsewhere", 8, "shift.blind_close", true, "SETTING_SCOPE_STORE", OTHER),
    ];
    expect(authorOf(writes, change, 25, STORE)?.id).toBe("right");
  });

  it("takes the store's own write, whatever the case of its id", () => {
    const writes = [write("own", 9, "shift.blind_close", true, "SETTING_SCOPE_STORE", STORE.toLowerCase())];
    expect(authorOf(writes, change, 25, STORE)?.id).toBe("own");
  });

  it("is none when no write made the value, such as a rollback", () => {
    expect(authorOf([], change, 25, STORE)).toBeUndefined();
  });
});

describe("the audit log's window", () => {
  const versions = [{ at_ms: 300 }, { at_ms: 200 }, { at_ms: 100 }];

  it("runs from a version to just before the next, open-ended for the newest", () => {
    expect(auditWindow(versions, 0)).toEqual({ since: 300 });
    expect(auditWindow(versions, 1)).toEqual({ since: 200, until: 299 });
    expect(auditWindow(versions, 2)).toEqual({ since: 100, until: 199 });
  });

  it("is the address the audit log reads its filters from", () => {
    expect(auditHref({ tenantId: TENANT, since: 200, until: 299 })).toBe(`/audit?tenant_id=${TENANT}&since_ms=200&until_ms=299`);
    expect(auditHref({ entityType: "setting", entityId: `shift.blind_close SETTING_SCOPE_STORE ${STORE}` })).toBe(
      `/audit?entity_type=setting&entity_id=shift.blind_close+SETTING_SCOPE_STORE+${STORE}`,
    );
    expect(auditHref({})).toBe("/audit");
  });
});
