---
kind: changed
---
- **The cloud takes in a store's events with half the database round trips.** Each event's two
  inserts are prepared once per database connection instead of on every event: about twice the
  events per second per connection, measured against a local PostgreSQL.
