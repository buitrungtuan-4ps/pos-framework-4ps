---
kind: added
upgrade_note: "`POST /admin/roles` takes `discount_ceilings`, a list of `{currency_code, amount_minor}`, where absent is `[]`. `PATCH /admin/roles/{role_id}` takes it too, and absent keeps the stored list. A list is refused `400`, naming `discount_ceilings`, when a code is not three upper-case letters, an amount is negative, a currency appears twice or there are more than 32 entries. `discount_ceiling_minor` is deprecated: it is now the ceiling in any currency the list does not name. The audit entries `role.create` and `role.update` record the list. In `role.update` it is the list the role holds after the update, the stored one when the request left it out."
---
- **The role API sets a discount ceiling per currency** (ADR-0303). `POST` and `PATCH /admin/roles`
  take one ceiling per currency, sorted by code when stored, so a role can carry 150,000 ₫ for its
  Vietnamese stores and ₹25.00 for its Indian ones. A client that does not send the list leaves it
  as it is.
