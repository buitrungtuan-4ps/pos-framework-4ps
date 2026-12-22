# ADR-0288 — A display category may have a parent

**Status** Accepted 2026-12-22 under the owner's approval of Phase 10 · **Owner** @maintainers-architecture ·
**Date** 2026-12-22 · Phase 10 · Relates to [ADR-0066](0066-cloud-catalog.md),
[ADR-0082](0082-catalog-and-layout-rebuild.md), [ADR-0033](0033-config-tree.md)

## Context

The owner asked whether the menu is a flexible parent/child tree of any depth. Today it is in one
place and not in the other:

- **Menus are a tree.** A menu names an optional `parent_menu_id`. The compiler walks the chain,
  most-specific-wins, refuses a cycle at publish, and the route refuses a cycle at the write. A store
  special over a brand menu over a tenant standard is how a store overrides prices.
- **The display taxonomy is two fixed levels.** `catalog_display_categories` and
  `catalog_display_subcategories` are two tables. `pos_proto::DisplayCategory` holds `buttons` and
  `subcategories`, and a `DisplaySubcategory` holds only `buttons`. A third level ("Drinks → Wine →
  Red") cannot be authored, and the till draws exactly two.
- **The chain walk has no depth limit.** It stops on a cycle, but a chain of a hundred menus is
  accepted and walked at every publish.

## Options considered

| Option | Pros | Cons |
|---|---|---|
| 1. Keep two levels | No work, no risk | The owner's question is answered "no"; "Drinks → Wine → Red" cannot be authored |
| 2. A recursive `children` wire field only | Smallest wire change | An older edge in a canary ring ignores the field and loses every button below the second level until it updates |
| 3. A parent column, `children`, and the legacy field still filled | Any depth to the limit; an older edge still shows every button; a flat layout compiles exactly as before; one tree rule shared with menus and areas | A button below the top level is sent twice until the legacy field is dropped; the sub-category table stays as a second way to make level two until it is deprecated |
| 4. A flat list with parent ids on the wire, the till builds the tree | No recursion in the wire type | More work in the till at every load; a larger UI change; a harder diff to read |

Option 3 is chosen: it is the only one that is flexible and safe for a mixed fleet.

## Decision

1. **Authoring.** `catalog_display_categories` gains a nullable `parent_display_category_id`
   (migration, additive). Null is a root, a tab on the till.
   - Create and update accept the field. The route refuses a parent that is unknown, that is the
     category itself or one of its descendants (a cycle), or that would make the tree deeper than
     `MAX_DISPLAY_DEPTH` = 4 levels. Each refusal is a `422` that names the field.
   - A layout button may name a category at any level, as it names any category today.
   - The `catalog_display_subcategories` table and its routes stay and still compile, as the child
     list of their category. New authoring uses the parent column; the console moves to it later.
2. **Wire, additive.** `pos_proto::DisplayCategory` gains `children: Vec<DisplayCategory>`, omitted
   when empty and defaulting to empty. `PROTOCOL_VERSION` does not change.
3. **The compiler builds the tree and fills the old field.**
   - Each root's direct children become `children`, recursively.
   - Each root's `subcategories` also lists one entry per child: the child's buttons, followed by
     every descendant's buttons in tree order. A till that reads only `subcategories` shows two
     levels and every button.
   - The compiler walks with a visited set and stops at `MAX_DISPLAY_DEPTH`. A category on a cycle,
     or deeper than the limit, is skipped with its buttons, as an archived one is today (the layout
     compiler is forgiving; ADR-0066).
   - Order: siblings by the minimum `sort` of the buttons in their subtree, then by id, the rule
     categories follow today.
4. **The till reads `children` when a category has them**, and `subcategories` otherwise. Roots
   stay the tab row. A child is a headed section, nested once per level. "Does this category sell
   anything?" is computed once per layout, not once per render.
5. **Menu chains get a limit.** `MAX_MENU_DEPTH` = 8. The compiler refuses a longer chain with a
   new `CompileError::InheritanceTooDeep`, and the parent route refuses the write that would create
   one.

## Out of scope, each its own decision later

Nested modifiers (a modifier choice with its own groups), combo/set items with choice slots, item
availability by time of day, per-store layout, and a tree for the operational item taxonomy.
`GAPS-AV.md` of Phase 10 lists each with a proposal.

## Consequences accepted

- **`pos-proto` changes**, so the owner reviews it (AGENTS.md §6). It is one optional field, with a
  round-trip test, and the old shape still loads.
- **A layout with children is larger on the wire**, because a button below level 1 is sent twice:
  once in `children` and once in the legacy `subcategories`. A layout is a few hundred buttons. The
  legacy field can be dropped from the compiler once every ring runs a till that reads `children`.
- **A chain deeper than eight menus stops publishing.** None exists in any demo or pilot tenant.
