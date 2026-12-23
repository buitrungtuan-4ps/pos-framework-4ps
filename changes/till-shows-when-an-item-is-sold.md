---
kind: added
---
- **The till says when an item that is not on sale now is sold.** An item outside its sale windows
  reads "Unavailable" with its windows under it, e.g. "Mon–Fri 06:00–10:30" ("T2–T6" in
  Vietnamese), so a cashier can tell a guest when it comes back. The window helpers are now one
  shared module, `packages/shared/time/weekly-windows.ts` (ADR-0292 decision 3).
