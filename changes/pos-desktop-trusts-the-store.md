---
kind: security
---
- **POS Desktop trusts the store's own root.** On a store whose `store_lan_tls` node is `OFFERED`
  or `REQUIRED`, POS Desktop shows the store-LAN root's fingerprint after pairing, computed on the
  computer itself, for comparison with POS Console → Devices. Trusting it adds the root to the
  current user's trust store (Windows), pins it for the app's own calls and its print agent, and
  opens the till over HTTPS (ADR-0281, ADR-0286).
