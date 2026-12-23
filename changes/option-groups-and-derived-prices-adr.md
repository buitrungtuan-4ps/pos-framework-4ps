---
kind: added
---
- **ADR-0291 and ADR-0292, proposed: one master item, option groups that carry their rules on the
  link, combos, and channel prices derived from one base.** A shared option group can be required on
  one item and optional on another, price each option from its item, at a fixed price, at the item's
  price plus an amount or a percentage, or free, pre-select a default and nest to three levels;
  half-and-half and combos are items with required groups. A channel's prices can follow a base
  channel by an amount or a percentage with a rounding step, and every way an order arrives prices
  through the same engine. The code follows in its own changes.
