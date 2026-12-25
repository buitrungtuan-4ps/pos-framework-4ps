---
kind: added
upgrade_note: "Two new settings on the `billing` node, `discount_entry` (default `DISCOUNT_ENTRY_AMOUNT_AND_RATE`) and `discount_rate_rounding` (default `DISCOUNT_ROUNDING_HALF_UP`). `POST /api/bills/{id}/discount` takes `rate` as well as `amount`; `amount` becomes optional in the request, exactly one of the two is required. `GET /api/menu` gains `discount_entry`. New refusals `DISCOUNT_ENTRY_OFF` and `DISCOUNT_ROUNDS_TO_NOTHING`."
---
- **A discount can be entered as a percentage** (ADR-0314). The discount panel offers Amount or
  Percentage. The store turns a percentage into an amount once, when it is applied, as that share of
  what is left on the bill, rounded by the store's own setting (half-up unless changed), and checks it
  against the person's limit like any discount. The event records the amount and the percentage it
  was entered as. A store can offer amounts only, percentages only, or both.
