---
kind: changed
---
- **A guest is told at once when their store cannot be reached.** While a store server has been out of contact
  with the cloud for three minutes, its QR menu and QR orders are refused and the page asks the guest to order
  with staff, instead of an order waiting for a store that cannot see it. `qr.offline_after_secs` sets the time,
  and `0` turns it off. Marketplace orders still wait for the store. (ADR-0348)
