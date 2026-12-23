---
kind: added
---
- **The cloud quotes a line as a store would price it.** `POST /admin/catalog/quote` prices an
  item with its options as a tree, on a menu as it is authored now and a store's tax table, with
  the store's own pricing function, and answers the breakdown: the item's price, what the options
  add, the unit price, the line total and the tax rate. It writes nothing and needs
  `console.reports.revenue` (ADR-0292 decision 4).
