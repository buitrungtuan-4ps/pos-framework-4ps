---
kind: added
upgrade_note: Migration 0132 adds the table config_node_drafts (additive, applied on boot, no backfill). Nothing writes it until the routes of ADR-0331 land.
---
- **A store's form-driven config nodes can keep a saved draft.** The cloud gains the table and
  store for one unpublished body per store and node (`locale`, `store_profile`, `channels`,
  `tender`, `qr`, `vendors`, `capabilities`), the first step of saving those editors as authored
  (ADR-0331).
