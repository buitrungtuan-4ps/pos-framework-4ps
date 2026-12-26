---
kind: changed
---
- **The order screen's two columns are the kit's `SplitPane`** (ADR-0321 decisions 1 and 5,
  migration step 2.5). On a terminal the bill's column is the package's `bill_width`, the menu takes
  the rest, and each scrolls on its own with Send and Take payment pinned under the bill, as before;
  the gap between them is the kit's, as on the pay screen. A package that puts the menu first now
  gives `bill_width` to the bill's column rather than the menu's. `SplitPane` gains `startWidth`,
  `endWidth` and `bounded`; the pay screen's panes are unchanged. Kit baselines added for
  `SplitPane/bounded`.
