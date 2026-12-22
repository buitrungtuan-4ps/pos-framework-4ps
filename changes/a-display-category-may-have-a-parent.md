---
kind: added
upgrade_note: Migration 0114 adds the nullable `catalog_display_categories.parent_display_category_id`. `pos_proto::DisplayCategory` and `GET /api/layout` gain an optional `children` (additive); a top-level category with children also lists each child as a sub-category, so an older edge keeps showing every button. A menu chain longer than eight menus no longer publishes.
---
- **The till's menu layout can nest to four levels.** A display category may sit under another
  ("Drinks → Wine → Red"). The till shows the top level as tabs and each level below as a headed
  section. A loop, an unknown parent or a fifth level is refused when it is saved. Menu inheritance
  chains are limited to eight menus. (ADR-0288)
