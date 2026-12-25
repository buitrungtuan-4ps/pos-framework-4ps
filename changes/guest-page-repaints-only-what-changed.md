---
kind: changed
---
- **Adding a dish on the guest page no longer redraws the whole page.** The page is now four
  independent regions (language bar, menu, order, status): adding a dish updates that dish's count
  ("2 in your order") and the order bar in place, so the menu keeps its scroll, and a menu re-read
  that finds nothing new repaints nothing (ADR-0324).
