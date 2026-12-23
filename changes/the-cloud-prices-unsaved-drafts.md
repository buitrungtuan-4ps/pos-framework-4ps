---
kind: added
---
- **The console's editors can price an unsaved option group or channel price rule.**
  `POST /admin/catalog/quote/drafts` prices up to 200 items at once with the draft in place,
  each item with and without each of the group's options, using the store's own pricing function.
  It stores nothing and needs `console.reports.revenue` (ADR-0292 decision 4).
