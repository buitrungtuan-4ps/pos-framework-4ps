---
kind: fixed
---
- **A guest is no longer told an order failed when the store was only slow.** The page says it is checking,
  keeps the order as it was sent until the store answers, and gives it back only if it never arrived. Nobody
  orders twice, and nothing added meanwhile is lost. A guest page whose first read of the menu fails tries
  again by itself, and goes on following an order already sent.
