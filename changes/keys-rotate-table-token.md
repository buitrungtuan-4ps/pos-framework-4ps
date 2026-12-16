---
kind: security
upgrade_note: Two optional cloud.toml keys, table_token_secret_previous and table_token_secret_previous_until_time, are written by pos-cloud keys rotate table-token; absent, QR ordering behaves exactly as before.
---
- **The table-token secret rotates without breaking printed QR codes.** `pos-cloud keys rotate
  table-token` writes a new `table_token_secret` and keeps the old one accepted for verification
  (never for minting) for 30 days by default, so the deployer can reprint table codes at their own
  pace (ADR-0280).
