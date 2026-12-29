---
kind: changed
---
- **A store's chain anchor no longer counts events without a chain, as there are none.** The field `unchained`
  leaves `store.chain.anchored`, and the cloud refuses an anchor whose own record carries no link.
