---
kind: added
upgrade_note: "New setting `config_history.versions_kept` (default 100, 21–10,000), applied by the cloud. It decides nothing until the config history moves to its own table (ADR-0306); no store behaves differently."
---
- **How many configuration versions the cloud keeps is a setting.** `config_history.versions_kept`
  can be set for every store, a brand, a store group or one store, from 21 to 10,000, default 100
  (ADR-0306).
