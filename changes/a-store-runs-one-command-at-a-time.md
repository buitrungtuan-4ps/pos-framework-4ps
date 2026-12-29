---
kind: fixed
---
- **Two tills cannot take the same payment twice.** The store server now carries out one change at a time,
  so two settles, voids or discounts of one bill at the same moment no longer both go through. A till that
  loses its connection right after Pay no longer leaves the store server believing the bill is unpaid: the
  payment, its receipt and its drawer are finished. A bill an older release recorded as paid twice is counted
  once when the store server starts. (ADR-0346)
