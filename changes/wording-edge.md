---
kind: added
upgrade_note: "The edge adds `GET /api/wording` behind the paired gate (additive), and keeps the `wording` node's till texts on its session; a till on an older release keeps showing its catalogue (ADR-0273)."
---
- **The till shows HQ's corrections to its words.** It reads them from the store like its other
  configuration, again whenever the `wording` node changes, and before anyone signs in from its
  last copy; a correction for a key it does not ship, or that drops a placeholder, is ignored and
  the shipped wording shows (ADR-0273).
