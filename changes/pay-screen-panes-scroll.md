---
kind: changed
upgrade_note: "The default package's pay screen now puts `pay_flow` in a `pay_layout` (ADR-0337), so it needs this release as its minimum edge version (ADR-0189). A published package whose pay screen does not name `pay_layout` draws as before, one scrolling body."
---
- **On the pay screen only the panes scroll; the amount owed and Take cash stay put** (ADR-0337).
  On a terminal the bill's side and the tenders each scroll on their own, so a long split by item no
  longer pushes the cash keys off the screen. On a phone and a tablet the amount owed stays pinned at
  the top on one line while the cashier works the keys below it. The bill's arithmetic scrolls with
  its pane.
