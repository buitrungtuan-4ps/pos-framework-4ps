---
kind: added
upgrade_note: "Adds `GET /admin/people/readiness` (console.people.read): how many of a tenant's active stores do not check each person's permissions yet and how many are ready to move; additive, no person named (ADR-0272)."
---
- **People counts the stores not checking each person's permissions yet.** A card on People says how
  many of the chain's stores do not check yet and how many of those are ready to move, with the list
  of them; each opens its readiness panel in place. The `permissions.enforced` help text now says the
  setting is deprecated and points at that panel (ADR-0272).
