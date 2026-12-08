---
kind: fixed
---
- **Channels & payments opens for a store with delivery apps, and a vendor-policy publish no longer
  removes them.** The store's `vendors` node holds the delivery connections the Integrations screen
  publishes (ADR-0215) and the vendor policies this screen publishes (ADR-0080). The screen read the
  connections as policies and showed a raw `TypeError`, leaving its other cards on defaults (QR
  showed off on a store running QR). Each writer now keeps the other's half of the node,
  `GET /admin/config/vendors` answers only the policies, and each card is read on its own: a card
  whose read fails says so in plain words and will not publish. A store whose node a policy publish
  already overwrote takes its delivery apps again on its next **Publish integrations**.
