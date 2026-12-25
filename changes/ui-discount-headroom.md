---
kind: changed
---
- **The discount panel shows what is left on the bill, and offers it.** The ceiling bounds the sum
  of a bill's discounts (ADR-0325), so the panel reads "Your limit 20,000₫ · Left on this bill
  5,000₫", or "Every discount on this bill needs a manager." when nothing is left. An amount above
  what is left asks for the manager before it is sent and offers "Apply 5,000₫ instead", which takes
  exactly what is left, with no manager. The till works the figure out from the session's ceiling
  and the bill's `manual_discount_total`, in integer minor units.
