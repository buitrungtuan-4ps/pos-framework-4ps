---
kind: changed
---
- **A role's discount ceiling is typed and shown as money.** People's role editor takes the ceiling
  in the currency of the store chosen in the top bar, with its decimals (`261.45` for INR rather
  than `26145`), and the role table shows each role's ceiling as money. What is stored and sent is
  unchanged: `discount_ceiling_minor`, a whole number of minor units. With no store chosen, or before
  its currency is read, the console keeps the minor-unit box it had.
