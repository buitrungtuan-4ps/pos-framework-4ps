# ADR-0333 — The till's entry may weigh 212 kB gzip, once, for the kit's phase 2 and 3 adoption

**Status** Accepted 2026-12-26 under the owner's decision of 2026-12-26 (raise the till's entry
ceiling once, by ADR, rather than lazy-load screens now) · **Owner** @maintainers-architecture ·
**Date** 2026-12-26 · Amends
[ADR-0320](0320-one-ui-standard-independent-regions-css-tokens-a-kit-grown-in-slices-and-gates.md)
decision 9 (the till entry's number only) · Relates to
[ADR-0321](0321-the-tills-frame-is-bounded-and-what-the-operator-sees-follows-the-device-class.md),
[ADR-0332](0332-the-guest-pages-own-files-may-weigh-eighteen-and-a-half-kilobytes-gzip-for-hydration.md)

## Context

- Step 1.7 holds the till's entry (the script and stylesheets `dist/index.html` loads first, gzip
  level 9) to **210,941 B** in `ui/scripts/bundle-budget.mjs`: 202,828 B on 2026-12-25 plus 4%.
  The ceiling only falls.
- On `main` at `68639cc6c` the entry is **210,297 B**: **644 B left**.
- Two open pull requests are held only by it. Each measured merged onto that `main`:
  - #1914, Pay on the kit's `SplitPane`: **+319 B**.
  - #1917, Shift's cards on `SegmentedControl` (the component's first eager use): **+678 B**,
    34 B over.
  - Both together: **+1,002 B**, 358 B over.
- The rest of the UI standard's phases 2 and 3 puts kit components on eagerly loaded screens.
  Estimated from the kit's measured cost, about 0.18 B gzip per byte of component source
  (`SegmentedControl`, 3.8 kB of source, costs 678 B; `SplitPane` with Pay's rewiring, 319 B):

  | Step | Adds | Estimate |
  |---|---|---|
  | 2.5 | `BillBar`, `ListRow`, `Stepper`, `RowMenu` | 1,750 B |
  | 2.6 | `MenuTile` with its count badge, repeat tap merges | 600 B |
  | 2.7 | `Money` (the formatter is already in the entry) | 150 B |
  | 2.8 | `OptionSheet`, `Region` error boundaries and their strings | 1,100 B |
  | 3.2, 3.3 | The counter's `TenderKey` keys, the discount's `SegmentedControl` (both already in the entry) | 200 B |
  | 3.4 | Back to the floor after settle, with its toast | 400 B |
  | | **Total** | **about 4,200 B** |

  The UI standard's step estimates are ±40%. Code a component replaces leaves the entry, so the
  gross figure is an upper bound.

## Options considered

| | Option | Against it |
|---|---|---|
| A | **Raise once to 212 × 1024 = 217,088 B, then only fall** | About 6 kB more on a till's first boot, about 34 ms at Slow 4G's 180,000 B/s, after each release |
| B | Lazy-load rare screens (Records, Devices, Setup) now | Needs reload-on-version and the chunk-load state on the till, and a boot measurement first. The UI standard leaves it to phase 6 for that reason |
| C | Keep 210,941 B and trim (comments are already stripped; inactive catalogues are phase 6) | Each kit PR would have to find bytes elsewhere first. The slices stall on unrelated work |

**A.**

## Decision

1. **The till entry's ceiling is 217,088 B gzip** (212 × 1024), measured as before. It is today's
   210,297 B, plus #1914 and #1917 (1,002 B), plus the phase 2–3 estimate (about 4,200 B), plus
   about 1,600 B (38%) for the estimate's error. It is room for the kit's adoption by phases 2 and
   3, not for a dependency, a new eagerly imported screen or a fourth catalogue.
2. **The gate moves in its own pull request**, after this record merges: `TILL_ENTRY_GZIP_MAX` in
   `ui/scripts/bundle-budget.mjs`, its comment and the figures `docs/capacity-and-reliability.md`
   and `docs/real-hardware-gates.md` quote.
3. **It only falls from here.** Until phase 3 ends, the room is held for the steps above: a pull
   request that makes the entry smaller need not lower the ceiling. When the last step of phase 3
   that touches the till merges, the next pull request sets it to the entry then measured plus
   2,048 B, never above 217,088 B, and from then on a smaller build lowers it in the same pull
   request, as before. The next raise needs a record of its own.
4. Lazy-loading rare screens stays a phase 6 option, taken only behind a boot measurement.

## Consequences accepted

- A till's first boot after a release downloads up to about 6 kB more gzip.
- A slice that would go past 217,088 B before phase 3 ends makes room first or brings its own record.
- No dependency, port, `pos-proto`, event, permission or setting change. ADR-0320's other ceilings
  and the console's, ADR-0327's and ADR-0332's stand.
