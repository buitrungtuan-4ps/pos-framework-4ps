# ADR-0337 — The pay screen's panes scroll on their own under a pinned amount, drawn by a `pay_layout` component

**Status** Accepted 2026-12-27 under the owner's decision of 2026-12-27 · **Owner**
@maintainers-architecture · **Date** 2026-12-27 · Carries out
[ADR-0321](0321-the-tills-frame-is-bounded-and-what-the-operator-sees-follows-the-device-class.md)
decision 1 on the pay screen · Adds to the catalogue of
[ADR-0190](0190-a-screen-is-drawn-from-the-package.md) · Follows
[ADR-0312](0312-the-order-screens-menu-is-arranged-in-the-catalog-and-drawn-per-device-class-from-the-package.md)'s
`order_layout` · Relates to [ADR-0024](0024-protocol-version-negotiation.md),
[ADR-0189](0189-a-store-runs-a-package-version-hq-pins.md)

## Context

- The pay screen is `screen_frame` → `pay_back`, `pay_flow` in the default package
  (`ui/src/package/default-package.json`). `pay_flow` draws two panes with the kit's `SplitPane`
  (`ui/src/screens/Pay.tsx`): the figure, split and tip, then the tenders and their keypad. It uses
  the **unbounded** mode, so the screen body scrolls both panes together. On a terminal a long split
  by item carries the cash keys off the screen; on a phone the amount owed scrolls away while the
  cashier is on the keys below it.
- ADR-0321 decision 1 says only a region scrolls and a primary action is never off-screen. The order
  screen gets that from `order_layout`, a catalogue component whose properties a package sets per
  device class. The pay screen has no such component, so a package cannot say how it is laid out.

## Options considered

| | Option | Against it |
|---|---|---|
| A | **A `pay_layout` component in the catalogue; the till bounds the pay screen inside it** | One more published component, never removable (ADR-0190) |
| B | Bound the pay screen in the till's code, by device class only | A layout no package can choose, unlike the order screen |
| C | Split `pay_flow` into a component per pane | Five or more new components before any package asks to reorder panes |

**A.**

## Decision

1. **`pay_layout`** joins the component catalogue in `pos-proto` (`crates/pos-proto/src/screen/catalogue.rs`).
   It holds children (the default package puts `pay_flow` in it) and is drawn on every class. It has
   two optional token properties:
   - `panes`: `side` (two columns, each its own `ScrollRegion`) or `stack` (one column, one
     `ScrollRegion`);
   - `start_width`: `narrow`, `medium` or `wide`, the start pane's width with `side`, from the
     layout's size tokens.

   Without them, the device class decides: `side` on a terminal, `stack` below it. Its
   `fallback_component` is `stack`, so a till older than it draws the children as today.
2. **Inside it the pay screen is bounded.** The amount owed is pinned at the top: at the head of the
   start pane with `side`, at the head of the column with `stack`, so it stays in view on a phone.
   Only the panes scroll; Take cash stays pinned at the foot (ADR-0321 decision 1). Only the amount
   owed is pinned; the bill's arithmetic scrolls with its pane. A package without `pay_layout` keeps
   today's single scrolling body.
3. **Additive, `PROTOCOL_VERSION` unchanged.** One new component id and its lines in
   `docs/snapshots/components.txt`, written by its generator
   (`POS_UPDATE_SNAPSHOTS=1 cargo test -p pos-proto snapshot`) in the code pull request, with
   `packages/package-renderer/src/components.ts`. Nothing is renamed or removed, and no event or
   edge↔cloud message changes. As ADR-0312 decision 6 did for `order_layout`, `PROTOCOL_VERSION`
   (`crates/pos-proto/src/lib.rs`, the edge↔cloud language, ADR-0024) does not move. A package
   version that names it carries this release as its minimum edge version (ADR-0189).
4. **This record is the `pos-proto` approval** AGENTS.md §7 asks for. The code pull request adds the
   component, puts the default package's pay screens in it, updates the visibility invariant
   (`ui/tests/visibility.spec.mjs`) for the pay screen with 3 and 30 lines on phone, tablet and
   terminal, measures the tap with `ui/perf/gate.mjs` before and after, and updates `docs/ui-ux.md`.

## Consequences accepted

- **UX:** the amount owed and Take cash are always on screen; a long split or tip panel scrolls in
  its own pane. On a short phone with the keypad open the pinned amount takes one line of height
  from what scrolls, so it is one line, not the whole figure block.
- **Multi-country, nothing hardcoded:** the layout comes from the package per device class; widths
  are size tokens, so a language with long labels can take a wider pane by a package version, not
  code. No country, currency or language branch.
- **Performance:** CSS only (grid rows and `overflow`), no new script dependency; the till's entry
  stays under ADR-0333's ceiling, and the tap stays within ADR-0208's budget, measured in the code PR.
- `pay_layout` is a contract from its first release; a later need to reorder the panes is a new
  record (option C), not a change to this one.
- No event, permission, route, setting or retention change.
