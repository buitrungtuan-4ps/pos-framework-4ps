---
kind: changed
upgrade_note: The default behaviour of the discount ceiling changes with the edge release. A person's ceiling now bounds the sum of the person-given discounts on one bill, not each discount on its own, so a cashier who has discounted a bill up to their ceiling needs a manager for the next discount on that bill, and manager calls rise on bills that collected several small discounts. The edge decides, so every device follows it at once; a till on an older release learns the limit from the refusal. `security.permission.overridden`'s `exceeded_by` now measures the part of a discount above the bill's headroom, which is the same figure as before for a bill's first discount. No event, permission or protocol version changes.
---
- **The discount ceiling bounds the sum of a bill's discounts** (ADR-0325). Under a 20,000₫ ceiling,
  five discounts of 20,000₫ on one bill no longer pass without a manager: the edge compares the
  person's ceiling with what the bill's person-given discounts already come to plus the new one, a
  rate counted as the amount it rounds to. A discount that would cross the ceiling is refused whole,
  never clipped, and a manager's approval still lets all of it through. Comps, fee waives and
  campaign discounts do not count.
