---
kind: changed
---
- **People's role editor sets a discount ceiling per currency** (ADR-0303). The editor shows a box
  for each currency the role names and one for the top-bar store's currency, each typed as money in
  its own currency's decimals. **Add a currency** adds a box for any other currency the platform
  knows. The role's older single ceiling is shown as "Any other currency" in minor units, and can be
  cleared but not set again. The role table lists each role's ceilings as money. Archiving a role
  keeps its ceilings.
