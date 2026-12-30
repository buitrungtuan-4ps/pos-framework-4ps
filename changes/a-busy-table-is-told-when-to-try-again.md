---
kind: fixed
---
- **A table that has reached its limit is told when to try again.** The guest page's menu read and order
  answered `429` with no `Retry-After`, so the page could only guess. The answer now carries the whole
  seconds until the table's window has room again.
