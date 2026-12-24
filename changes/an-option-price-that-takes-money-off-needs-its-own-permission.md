---
kind: changed
upgrade_note: "New console permission `console.catalog.negative_option_price`, held by default by the Owner and Admin console roles (and so by the standard roles Super Admin and Admin). `POST`/`PATCH /admin/catalog/modifier-groups` now also require it when a write adds or changes a negative `ITEM_PLUS_AMOUNT` amount or `ITEM_PLUS_PERCENT` share on an option or an item's override, and refuse `403 PERMISSION_DENIED` naming it otherwise. Stored negative prices are untouched and keep pricing as before. A console refusal that names a missing permission now reads \"You need: <label>\"."
---
- **An option price that takes money off needs its own permission** (ADR-0301). "No cheese:
  −10,000 ₫" (item + a negative amount or percent) is set only by someone holding
  `console.catalog.negative_option_price`, Owner and Admin by default. A price already stored keeps
  working, and edits that keep, remove or raise it need nothing more. Without the permission the
  Modifiers editor shows a stored one read-only, explains under the field why a new one cannot be
  saved, and any refusal that names a missing permission says "You need: <label>. Ask someone who
  holds it." in English, Vietnamese and Japanese.
