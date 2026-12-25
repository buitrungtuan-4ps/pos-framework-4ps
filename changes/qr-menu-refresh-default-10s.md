---
kind: changed
upgrade_note: The default of `qr.menu_refresh_secs` falls from 30 to 10 seconds (ADR-0319). A store that never set it has its open guest QR pages re-read the menu three times as often, each re-read of an unchanged menu a `304` with no body; a store that wants the old pace sets the value to 30. Stores that set a value keep it.
---
- **An open guest QR menu re-reads every 10 seconds by default** instead of 30 (ADR-0319), so a
  dish sold out at the till greys out or disappears on the guest's phone within about 15 seconds at
  worst. The bounds (`0` to `3600`) and the scopes the setting is written at are unchanged.
