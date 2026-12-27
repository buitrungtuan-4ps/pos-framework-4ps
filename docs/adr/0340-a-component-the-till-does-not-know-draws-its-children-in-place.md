# ADR-0340 — A component the till does not know draws its children in place

**Status** Accepted 2026-12-27 (the owner approved the reviewer's option C) · **Owner**
@maintainers-architecture · **Date** 2026-12-27 · Supersedes in part
[ADR-0190](0190-a-screen-is-drawn-from-the-package.md) decision 4 (what an unknown component
draws) · Relates to [ADR-0111](0111-a-second-origin-may-address-the-edge.md),
[ADR-0189](0189-a-store-runs-a-package-version-hq-pins.md),
[ADR-0337](0337-the-pay-screens-panes-scroll-on-their-own-under-a-pinned-amount-drawn-by-a-pay-layout-component.md)

## Context

- ADR-0190 decision 4 says a till meeting a component its release lacks draws its
  `fallback_component`, or a slot saying the till needs an update. The renderer
  (`packages/package-renderer/src/render.tsx`, `RenderNode`) only draws the slot, and the node's
  children go with it.
- It cannot do better by reading the fallback: `fallback_component` is **catalogue data of the
  release that introduces a component** (`crates/pos-proto/src/screen/catalogue.rs`). A
  `ScreenNode` on the wire carries only `component_id`, `properties` and `children`, so an older
  renderer never sees a newer component's fallback.
- ADR-0189 decision 5 (`pos_core::package::check_screens`, the edge's `EDGE_TOO_OLD`) keeps a
  package above a store's release off that store. An unknown node still reaches a till two ways: a
  **tab loaded before an OTA** keeps its old bundle (nothing in `ui/src` reloads it), and ADR-0111
  allows a **second-origin app older than its edge** (`ui/src/api/edgeVersion.ts` checks only "app
  ahead of edge").
- The hazard is concrete: ADR-0337's `pay_layout` holds `pay_flow`. On an old till today the slot
  replaces both, and the till cannot take payment.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Keep the slot for every unknown node | An unknown container hides every known component under it (the pay screen above) |
| B | Write each node's fallback on the wire at publish | A `pos-proto` wire change for a case ADR-0189 decision 5 already keeps rare |
| C | **Draw an unknown node's children in place; the slot only for an unknown leaf** | The children lose the unknown container's layout until the till updates |

**C.**

## Decision

1. **An unknown node with children draws them**, in order, in place, in the renderer's plain flow
   (no layout of its own), under the same depth limit. **An unknown node without children draws
   the needs-update slot**, and the rest of the screen draws, as before.
2. **A child-holding component's fallback holds children too, or it has none.** A `pos-proto` test
   over `CATALOGUE` enforces it, so an up-to-date till's fallback and an old till's drawing agree:
   both show the children.
3. **The till offers a reload when it is older than its edge**, so a stale tab does not stay
   behind; that is its own change.
4. **Per-node fallback on the wire (option B) is deferred.** Its trigger is HQ wanting stores to
   run package versions newer than their release.
5. **No `pos-proto` wire, `PROTOCOL_VERSION` or snapshot change.** The renderer change, its tests,
   the catalogue test and the docs land in one code pull request after this record.

## Consequences accepted

- **UX:** an old till shows every component it knows. A `pay_layout` reaching one draws `pay_flow`
  as today's single scrolling body, so it can still take payment. ADR-0337's sentence that an older
  till "draws the children as today" now holds.
- **Multi-country, nothing hardcoded:** the rule is the renderer's, for every package; no
  component, country or business type is named in code.
- **Performance:** a few bytes in the shared renderer; the walk stays bounded by `DEPTH_MAX` and
  `NODES_MAX`.
- A newer container's own layout (panes, columns) is missing on an old till until it updates; the
  reload of decision 3 shortens that window.
