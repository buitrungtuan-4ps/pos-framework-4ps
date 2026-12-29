---
kind: changed
upgrade_note: Close a store's last shift before you archive it. From now on nobody can sign in at an archived store's tills.
---
- **An archived store names no staff** (ADR-0362, amendment 1). Archiving a store takes its people's names, codes
  and PINs out of its configuration, and nobody can sign in at its tills. Restoring it publishes the people
  assigned to it at that moment.
