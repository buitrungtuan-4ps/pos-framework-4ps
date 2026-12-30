---
kind: changed
upgrade_note: "New read route `GET /admin/reports/revenue-by-store`, behind `console.reports.revenue`, as a store's own revenue is."
---
- **Comparing stores in Reports is one read** for the whole chain, a page at a time and the highest
  revenue first. It was one request per store, all at once. A store that settled in two currencies
  has a row for each, where the two amounts were added up.
