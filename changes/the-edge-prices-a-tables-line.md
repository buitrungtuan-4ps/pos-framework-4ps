---
kind: security
upgrade_note: The store server now prices every table line itself from its menu and tax table (ADR-0290). The amounts, name and tax rate a till sends on `POST /api/tables/{id}/lines` are no longer recorded (an open-price item's typed price still is, within its bounds). A line whose item, modifier or tax rate the store's menu lacks is refused (`ITEM_NOT_SELLABLE`, `TAX_RATE_NOT_CONFIGURED`) instead of recorded at the device's figures. Lines already on open tables keep their amounts. A store that has synced no menu is unchanged.
---
- **A table line is priced by the store server, not by the device.** Before, a paired till could
  put any item on a table at any price and any tax rate with `sales.line.add` alone, around the
  price override's reason and approver. Now the table path prices like the counter path, and a lower
  price is a price override (ADR-0219).
