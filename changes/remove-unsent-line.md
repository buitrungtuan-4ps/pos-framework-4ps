---
kind: added
upgrade_note: The edge adds the event `sales.order_line.removed` and the route `POST /api/lines/{id}/remove` (ADR-0263). Both are additive. A cloud built before this release keeps a removed line as ordered and not sold in the product mix until it is updated, so update the cloud before the stores, as usual.
---
- **A dish the kitchen has not been sent comes off with one tap and no reason.** The till shows
  **Xóa** on an unsent line, and **−** at one removes it. The edge records `sales.order_line.removed`
  under `sales.line.add`, with no reason and no manager. Nothing prints, no stock moves, and no X,
  Z or void figure counts it. The console's product mix leaves it out of "ordered". A sent line is
  still voided with a reason and, being fired, a manager's PIN (ADR-0263).
