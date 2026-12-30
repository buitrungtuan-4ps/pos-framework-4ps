---
kind: changed
---
- **Alerts and Shared settings read only what they show.** The Alerts list comes with the names of the chains and
  stores it is about, and no longer reads every chain's whole store list with each refresh. Shared settings asks
  which release each store runs (`GET /admin/fleet/releases`) instead of the whole fleet.
