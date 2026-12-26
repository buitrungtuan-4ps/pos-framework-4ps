---
kind: changed
upgrade_note: "A published package whose order screen puts `order_menu` before `order_column` (the menu first) now has its columns sized as ADR-0312 decision 2 says, which it was not before: its `bill_width` sizes the bill's column, where it used to size the menu's, and with no `bill_width` the menu is 20 rem and the bill takes the rest, where the bill used to be 20 rem. On a terminal such a package's bill changes width after the upgrade; check such a package's order screen on a terminal once upgraded, and set the `bill_width` meant for the bill. A package that puts the bill first, as the default package does, draws as before."
---
- **The order screen's two columns are the kit's `SplitPane`** (ADR-0321 decisions 1 and 5,
  migration step 2.5). On a terminal the bill's column is the package's `bill_width`, the menu takes
  the rest, and each scrolls on its own with Send and Take payment pinned under the bill, as before;
  the gap between them is the kit's, as on the pay screen. A package that puts the menu first now
  gives `bill_width` to the bill's column rather than the menu's. `SplitPane` gains `startWidth`,
  `endWidth` and `bounded`; the pay screen's panes are unchanged. Kit baselines added for
  `SplitPane/bounded`.
