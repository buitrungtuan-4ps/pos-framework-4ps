---
kind: changed
upgrade_note: The desktop installer's product name is now "POS Desktop" (publisher "POS community"), so a fresh Windows install goes to a "POS Desktop" folder and registers a "POS Desktop" login entry. The Windows installer has never been fielded, so no installed copy is orphaned; the binary `pos-station`, the app id `com.pizza4ps.pos-station` (its data directory and stored pairing) and the Linux package's files are unchanged.
---
- **POS Station is now POS Desktop** (ADR-0274). The installer, tray, windows and status page name
  the app "POS Desktop" and its parts "POS Store Server", "POS Cloud" and "POS Print Agent"
  ("Máy chủ cửa hàng", "Dịch vụ in" in Vietnamese); a till is "Quầy thu ngân". The Windows signing
  script's default description reads "POS Desktop".
