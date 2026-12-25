# Permission matrix

Generated from `crates/pos-core/src/permission.rs`. Do not edit by hand — run `POS_UPDATE_SNAPSHOTS=1 cargo test -p pos-core`. A `✓` is a default grant; roles are data, so a deployment overrides these in the cloud.

**The `KIOSK` role is not a column here and not a role row.** It is the code constant `KIOSK_GRANTS` ([ADR-0224](adr/0224-self-order-is-a-guest-page-and-a-kiosk.md) decision 4): `sales.line.add` and `billing.bill.open`, which no tenant can widen. A kiosk's staff record is not stored either: the store derives one for each terminal the published `devices` node makes `DEVICE_CLASS_KIOSK`, with the terminal's own id, no code to type and no PIN.

| id | group | risk | PIN | OWNER | MANAGER | SUPERVISOR | CASHIER | SERVER | COOK |
|---|---|---|---|---|---|---|---|---|---|
| `sales.line.void_fired` | SALES | HIGH | yes | ✓ | ✓ | ✓ | · | · | · |
| `sales.item.open` | SALES | MEDIUM | · | ✓ | ✓ | ✓ | ✓ | ✓ | · |
| `sales.item.mark_unavailable` | SALES | LOW | · | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| `sales.order.transfer` | SALES | LOW | · | ✓ | ✓ | ✓ | · | ✓ | · |
| `sales.order.confirm_qr` | SALES | MEDIUM | · | ✓ | ✓ | ✓ | ✓ | ✓ | · |
| `sales.table.manage` | SALES | LOW | · | ✓ | ✓ | ✓ | ✓ | ✓ | · |
| `sales.line.add` | SALES | LOW | · | ✓ | ✓ | ✓ | ✓ | ✓ | · |
| `sales.line.fire` | SALES | LOW | · | ✓ | ✓ | ✓ | ✓ | ✓ | · |
| `sales.ticket.bump` | SALES | LOW | · | ✓ | ✓ | ✓ | · | · | ✓ |
| `billing.discount.apply` | BILLING | MEDIUM | · | ✓ | ✓ | ✓ | ✓ | ✓ | · |
| `billing.discount.override_ceiling` | BILLING | HIGH | yes | ✓ | ✓ | · | · | · | · |
| `billing.comp.apply` | BILLING | HIGH | yes | ✓ | ✓ | ✓ | · | · | · |
| `billing.price.override` | BILLING | HIGH | yes | ✓ | ✓ | · | · | · | · |
| `billing.bill.void` | BILLING | HIGH | yes | ✓ | ✓ | · | · | · | · |
| `billing.bill.void_settled` | BILLING | HIGH | yes | ✓ | ✓ | · | · | · | · |
| `billing.refund.issue` | BILLING | HIGH | yes | ✓ | ✓ | · | · | · | · |
| `billing.receipt.reprint` | BILLING | MEDIUM | · | ✓ | ✓ | ✓ | ✓ | · | · |
| `billing.bill.open` | BILLING | LOW | · | ✓ | ✓ | ✓ | ✓ | ✓ | · |
| `billing.bill.split` | BILLING | LOW | · | ✓ | ✓ | ✓ | ✓ | ✓ | · |
| `billing.payment.take` | BILLING | LOW | · | ✓ | ✓ | ✓ | ✓ | ✓ | · |
| `billing.fee.waive` | BILLING | HIGH | yes | ✓ | ✓ | · | · | · | · |
| `cash.drawer.open_no_sale` | CASH_AND_SHIFTS | HIGH | yes | ✓ | ✓ | ✓ | · | · | · |
| `cash.shift.open` | CASH_AND_SHIFTS | LOW | · | ✓ | ✓ | ✓ | ✓ | · | · |
| `cash.shift.close` | CASH_AND_SHIFTS | MEDIUM | · | ✓ | ✓ | ✓ | ✓ | · | · |
| `cash.shift.manage_other_till` | CASH_AND_SHIFTS | MEDIUM | yes | ✓ | ✓ | ✓ | · | · | · |
| `cash.drawer.override_assignment` | CASH_AND_SHIFTS | HIGH | yes | ✓ | ✓ | ✓ | · | · | · |
| `cash.movement.record` | CASH_AND_SHIFTS | MEDIUM | · | ✓ | ✓ | ✓ | ✓ | · | · |
| `reports.takings.view` | REPORTS | MEDIUM | · | ✓ | ✓ | ✓ | · | · | · |
| `reports.shift.read_x` | REPORTS | MEDIUM | · | ✓ | ✓ | · | · | · | · |
| `reports.shift.read_expected_cash` | REPORTS | MEDIUM | · | ✓ | ✓ | · | · | · | · |
| `inventory.stocktake.perform` | MENU_AND_INVENTORY | MEDIUM | · | ✓ | ✓ | ✓ | · | · | · |
| `inventory.receipt.record` | MENU_AND_INVENTORY | LOW | · | ✓ | ✓ | ✓ | · | · | · |
| `inventory.waste.record` | MENU_AND_INVENTORY | LOW | · | ✓ | ✓ | ✓ | · | · | ✓ |
| `menu.item.edit` | MENU_AND_INVENTORY | MEDIUM | · | ✓ | ✓ | · | · | · | · |
| `admin.device.manage` | STORE_ADMINISTRATION | HIGH | · | ✓ | ✓ | · | · | · | · |
| `admin.config.edit` | STORE_ADMINISTRATION | MEDIUM | · | ✓ | ✓ | · | · | · | · |
| `admin.package.choose` | STORE_ADMINISTRATION | MEDIUM | · | ✓ | ✓ | · | · | · | · |
| `data.record.write` | SALES | LOW | · | ✓ | ✓ | ✓ | ✓ | ✓ | · |
| `data.personal.read` | STORE_ADMINISTRATION | HIGH | · | ✓ | ✓ | · | · | · | · |
| `integrations.lookup.run` | SALES | MEDIUM | · | · | · | · | · | · | · |
| `cloud.tenant.manage` | CLOUD_ADMINISTRATION | HIGH | · | ✓ | · | · | · | · | · |
| `cloud.staff.manage` | CLOUD_ADMINISTRATION | HIGH | · | ✓ | · | · | · | · | · |
| `admin.kiosk.exit` | STORE_ADMINISTRATION | MEDIUM | yes | ✓ | ✓ | · | · | · | · |
