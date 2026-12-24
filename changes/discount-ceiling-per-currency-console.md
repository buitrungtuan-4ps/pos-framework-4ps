---
kind: changed
---
- **People's role editor sets a discount ceiling per currency** (ADR-0303). This supersedes the
  entry *A role's discount ceiling is typed and shown as money*: the ceiling is no longer one figure
  typed in the top-bar store's currency. The editor shows a box for each currency the role names and
  one for the top-bar store's currency, each typed as money in its own currency's decimals, and
  **Add a currency** adds a box for any other currency the platform knows. The role's older single
  ceiling is shown as "Any other currency" in minor units, and can be cleared but not set again.
  While it stands, an empty box uses it, which the box's placeholder says, and saving a role that
  empties a box it had asks once first, since that store's ceiling may rise; `0` needs a manager for
  every discount. The role table lists each role's ceilings as money. Archiving a role keeps its
  ceilings. A money box in Vietnamese now refuses a `.` that is not between groups of three digits,
  so `25.50` is no longer read as 2,550.
