---
kind: added
---
- **The floor read carries each seated table's guest count.** `GET /api/floor` gains
  `guest_counts`, beside `seated_times`, so a till that reloads or resyncs learns how many sit at a
  table that has ordered nothing yet; a seated table absent from it was seated without a count.
