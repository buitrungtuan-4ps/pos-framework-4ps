---
kind: changed
---
- **A guest on a failing network is told the menu may be out of date.** The guest page's menu
  re-reads now wait twice as long after each failure in a row (up to two minutes, with a little
  jitter), return to the store's pace after one success, and after three failures say "the menu may
  be out of date" until a read succeeds. Ordering stays possible: the store checks the order.
