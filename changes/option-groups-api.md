---
kind: added
---
- **The console API authors a modifier group's options and item attachments (ADR-0291).** Each
  option can be priced from its item, at a fixed price, at the item's price plus an amount or a
  percentage, or free, be preselected and allow a quantity; each item the group is attached to can
  have its own minimum, maximum, order and option overrides, so one group is required on one item and
  optional on another. A broken rule — a price mode without its amount, a duplicate, a loop, or
  options nested more than three items deep — is refused `422` naming the field.
