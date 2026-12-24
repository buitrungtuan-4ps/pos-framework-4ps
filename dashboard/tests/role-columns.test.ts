// A role's permissions read as the groups it covers, named, rather than a bare count (ux-hq #25).

import { describe, expect, it } from "vitest";

import type { PermissionInfo, RoleTemplate } from "../src/api/schemas";
import { groupName, groupsGranted, standardRoleLabel } from "../src/components/role-columns";
import { setLocale } from "../src/i18n";

function permission(id: string, group: string): PermissionInfo {
  return { id, group, risk: "LOW", pin_required: false, description: id };
}

const CATALOGUE = [
  permission("sales.line.add", "SALES"),
  permission("sales.line.fire", "SALES"),
  permission("billing.payment.take", "BILLING"),
  permission("sales.ticket.bump", "SALES"),
  permission("admin.device.manage", "STORE_ADMINISTRATION"),
];

function role(permissions: string[], withApproval: string[] = [], standard: string | null = null): RoleTemplate {
  return {
    role_template_id: "01J00000000000000000000000",
    tenant_id: "01J00000000000000000000001",
    name: "Thu ngân",
    permissions,
    permissions_with_approval: withApproval,
    discount_ceiling_minor: null,
    discount_ceilings: [],
    status: "active",
    standard_role: standard,
    etag: "1",
  };
}

describe("role columns", () => {
  it("names each group a role grants once, in catalogue order", () => {
    setLocale("vi");
    const cashier = role(["billing.payment.take", "sales.line.fire"], ["admin.device.manage"]);
    expect(groupsGranted(cashier, CATALOGUE)).toEqual(["Bán hàng", "Thanh toán", "Quản trị cửa hàng"]);
  });

  it("names nothing for a role that grants nothing, and keeps a token it does not know", () => {
    setLocale("en");
    expect(groupsGranted(role([]), CATALOGUE)).toEqual([]);
    expect(groupName("CASH_AND_SHIFTS")).toBe("Cash and shifts");
    expect(groupName("SOMETHING_NEW")).toBe("SOMETHING_NEW");
  });

  it("badges a role with the standard role its key names, never by its name", () => {
    setLocale("en");
    expect(standardRoleLabel(role([], [], "STANDARD_ROLE_STORE_CASHIER"))).toBe("Standard: Store cashier");
    // Named "Thu ngân" like a cashier preset, but made by HQ: no key, no badge.
    expect(standardRoleLabel(role([]))).toBeNull();
    // A key a newer cloud names that this console does not know yet: no badge rather than a token.
    expect(standardRoleLabel(role([], [], "STANDARD_ROLE_SOMETHING_NEW"))).toBeNull();
    setLocale("vi");
    expect(standardRoleLabel(role([], [], "STANDARD_ROLE_KITCHEN"))).toBe("Chuẩn: Bếp");
  });
});
