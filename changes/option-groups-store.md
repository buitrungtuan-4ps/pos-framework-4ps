---
kind: added
upgrade_note: Migration 0116 adds `pricing_mode`, `split`, `kitchen_only` and `name_translations` to `catalog_modifier_groups` and two tables, `catalog_modifier_group_options` and `catalog_modifier_group_assignments`. Additive; existing groups read exactly as before, and the legacy member and attachment lists are still written.
---
- **A modifier group can hold its options and its item attachments as rows of their own (ADR-0291).**
  Each option records its price mode, amount, preselection, maximum quantity and order; each
  attachment records that item's own minimum, maximum, order and option overrides. The console
  reads the new fields on a group; editing them comes in a later change.
