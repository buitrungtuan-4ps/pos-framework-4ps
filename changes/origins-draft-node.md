---
kind: added
upgrade_note: PUT /admin/config/origins takes an optional publish (default true); with false it saves the store's draft of origins (202) after every check its publish runs, and the draft routes, the draft preview, staleness and audit apply as for the other draft nodes (ADR-0343). Older clients that send no publish behave as before. No migration.
---
- **A store's allowed origins are saved as a draft and applied from Settings.** `origins` is the
  eighth node a store keeps a draft of (ADR-0343). The console's Settings area has an Allowed
  origins group that saves the list as a draft, shows what applying it changes, and applies it; the
  old Allowed origins screen links there.
