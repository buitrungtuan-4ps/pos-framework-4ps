---
kind: security
upgrade_note: "pos_print_agent reads two new optional configuration fields, store_root_path and store_root_sha256, and gains --pin-store-root. An agent without them behaves as before."
---
- **POS Desktop and the print agent trust the store's own root.** On a store whose
  `store_lan_tls` node is `OFFERED` or `REQUIRED`, POS Desktop shows the store-LAN root's
  fingerprint after pairing, computed on the computer itself, for comparison with POS Console →
  Devices. Trusting it adds the root to the current user's trust store (Windows), pins it for the
  app's own calls and the print agent, and opens the till over HTTPS. A standalone print agent pins
  the root with `pos_print_agent --pin-store-root <fingerprint>` (ADR-0281, ADR-0286).
