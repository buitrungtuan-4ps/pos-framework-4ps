---
kind: added
---
- **An alert says when POS Cloud is short of a store's events.** The cloud compares a store's count of events
  and the last chain hash of each business day with what it holds (`POST /sync/stores/{store_id}/reconcile/days`,
  ADR-0381). A day still short after the store has sent again everything it holds raises the Critical alert
  **Events missing from POS Cloud**, with the store, the days and the number of events. It clears once the day
  is whole.
