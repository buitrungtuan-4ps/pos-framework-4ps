---
kind: fixed
---
- **The store server refuses a payment nobody could make.** A settle with a negative amount, or with one
  payment that does not cover itself, is refused (`NEGATIVE_CHANGE`) even where another makes up for it. A
  merge that names the same bill twice is refused, where it used to count that bill's discount twice.
