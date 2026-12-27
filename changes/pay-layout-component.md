---
kind: added
upgrade_note: "The component catalogue gains `pay_layout` (ADR-0337), which holds the pay screen's `pay_flow` and takes the optional properties `panes` (`side`, `stack`) and `start_width` (`narrow`, `medium`, `wide`); its `fallback_component` is `stack`. Additive: nothing is renamed or removed and `PROTOCOL_VERSION` is unchanged (ADR-0312 decision 6). A package version that names it needs this release as its minimum edge version (ADR-0189). A package that does not name it draws the pay screen as before."
---
- **A package can lay out the pay screen** (ADR-0337). The screen designer offers a *Payment layout*
  component that bounds the pay screen to the till's frame: two panes side by side or one column,
  each scrolling on its own, with the amount owed pinned at the top and Take cash at the foot. On the
  console, the *Side by side* choice is now worded for any layout rather than for the bill alone.
