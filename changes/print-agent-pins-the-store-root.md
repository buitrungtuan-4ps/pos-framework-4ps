---
kind: security
upgrade_note: "pos_print_agent reads two new optional configuration fields, store_root_path and store_root_sha256, and gains --pin-store-root. An agent without them behaves as before."
---
- **The print agent pins the store's own root.** On a store whose `store_lan_tls` node is
  `OFFERED` or `REQUIRED`, `pos_print_agent --pin-store-root <fingerprint>` downloads the store-LAN
  root, checks it against the fingerprint POS Console → Devices shows, and keeps it. The agent then
  trusts that root alone, over TLS 1.3, for an `https://` store server (ADR-0281).
