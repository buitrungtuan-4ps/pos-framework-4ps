// The People screen's role table, and the words for a permission group (ux-hq #25).
//
// A role's permissions used to read as bare counts ("27 · 12 cần phê duyệt"), and the role drawer
// headed each group with its token (`BILLING`). Both now say which groups a role covers, in the
// console's language, with the count of those that need an approver beside them.

import { Show } from "solid-js";

import type { PermissionInfo, RoleTemplate } from "../api/schemas";
import { type MessageKey, t } from "../i18n";
import { grantsOf } from "../lib/role-grants";
import { ceilingLabel, ceilingSortValue } from "./RoleCeiling";
import type { Column } from "./kit";
import { technicalColumn } from "./technical-column";
import { StatusBadge } from "./ui";

/** The catalogue's permission groups, in the order the catalogue lists them. */
const GROUP_KEYS: Readonly<Record<string, MessageKey>> = {
  SALES: "people.permissionGroup.SALES",
  BILLING: "people.permissionGroup.BILLING",
  CASH_AND_SHIFTS: "people.permissionGroup.CASH_AND_SHIFTS",
  REPORTS: "people.permissionGroup.REPORTS",
  MENU_AND_INVENTORY: "people.permissionGroup.MENU_AND_INVENTORY",
  STORE_ADMINISTRATION: "people.permissionGroup.STORE_ADMINISTRATION",
  CLOUD_ADMINISTRATION: "people.permissionGroup.CLOUD_ADMINISTRATION",
};

/**
 * The label of each standard role a tenant's role may have been seeded as (ADR-0294 decision 1), by
 * the `standard_role` the role API names. The HQ preset and a role HQ made name none.
 */
const STANDARD_ROLE_KEYS: Readonly<Record<string, MessageKey>> = {
  STANDARD_ROLE_COUNTRY_MANAGER: "people.standardRole.country_manager",
  STANDARD_ROLE_BRANCH_MANAGER: "people.standardRole.branch_manager",
  STANDARD_ROLE_STORE_MANAGER: "people.standardRole.store_manager",
  STANDARD_ROLE_STORE_LEADER: "people.standardRole.store_leader",
  STANDARD_ROLE_STORE_CASHIER: "people.standardRole.store_cashier",
  STANDARD_ROLE_STORE_SERVICE: "people.standardRole.store_service",
  STANDARD_ROLE_KITCHEN: "people.standardRole.kitchen",
};

/**
 * The standard role a role comes from, named in the console's language, or `null` for one that
 * comes from none — or from one this console does not know yet. Read from the role's own key, so
 * a preset HQ has renamed keeps its badge and a role HQ named like a preset gets none.
 */
export function standardRoleLabel(role: RoleTemplate): string | null {
  const key = role.standard_role == null ? undefined : STANDARD_ROLE_KEYS[role.standard_role];
  return key === undefined ? null : t("people.roleFromStandard", { role: t(key) });
}

/** A permission group's name in the console's language; the token itself for one it does not know. */
export function groupName(group: string): string {
  const key = GROUP_KEYS[group];
  return key === undefined ? group : t(key);
}

/** The groups a role grants anything in, in catalogue order, named. */
export function groupsGranted(role: RoleTemplate, catalogue: readonly PermissionInfo[]): string[] {
  const granted = new Set(grantsOf(role).granted);
  const groups: string[] = [];
  for (const info of catalogue) {
    if (granted.has(info.id) && !groups.includes(info.group)) {
      groups.push(info.group);
    }
  }
  return groups.map(groupName);
}

/**
 * The role table's columns: name with its standard badge, the groups it grants, its discount
 * ceilings, each as money in its own currency and sorted by what the top-bar store's `currency`
 * reads (ADR-0303), status, and its id on request.
 */
export function roleColumns(
  catalogue: () => readonly PermissionInfo[],
  currency: () => string | null,
): Column<RoleTemplate>[] {
  return [
    {
      key: "name",
      header: t("people.roleName"),
      sortValue: (row) => row.name,
      cell: (row) => (
        <span class="inline-flex flex-wrap items-center gap-2">
          <span>{row.name}</span>
          <Show when={standardRoleLabel(row)}>
            {(label) => <StatusBadge tone="neutral" label={label()} />}
          </Show>
        </span>
      ),
    },
    {
      key: "permissions",
      header: t("people.permissionCount"),
      sortValue: (row) => grantsOf(row).granted.length,
      cell: (row) => (
        <span class="text-ink-muted">
          {groupsGranted(row, catalogue()).join(", ") || t("people.grantsNothing")}
          <Show when={grantsOf(row).withApproval.length > 0}>
            {" · "}
            {t("people.permissionCountWithApproval", { count: grantsOf(row).withApproval.length })}
          </Show>
        </span>
      ),
    },
    {
      key: "ceiling",
      header: t("people.roleCeiling"),
      sortValue: (row) => ceilingSortValue(row, currency()),
      cell: (row) => <span class="text-ink-muted">{ceilingLabel(row)}</span>,
    },
    {
      key: "status",
      header: t("people.status"),
      cell: (row) => (
        <Show when={row.status === "archived"} fallback={<StatusBadge tone="active" label={t("status.active")} />}>
          <span data-outcome="role-archived">
            <StatusBadge tone="archived" label={t("status.archived")} />
          </span>
        </Show>
      ),
    },
    technicalColumn((row) => row.role_template_id),
  ];
}
