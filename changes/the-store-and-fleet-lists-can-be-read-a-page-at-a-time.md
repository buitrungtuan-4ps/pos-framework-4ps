---
kind: added
upgrade_note: "`GET /admin/stores` and `GET /admin/fleet` take `limit`, `offset`, `q`, `sort` and `order`, and then answer `items`, `total`, `limit` and `offset`. Without `limit` both answer every store as an array, as before. The cloud database gains two indexes on `stores`."
---
- **The store and fleet lists can be read a page at a time** (ADR-0098). The server searches by name,
  sorts and counts, so a chain of a thousand stores is not sent whole to show twelve.
