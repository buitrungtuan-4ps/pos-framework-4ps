---
kind: changed
upgrade_note: "New permission `reports.shift.read_expected_cash` (no PIN; default roles Manager and Owner). Migration `0126` grants it once, directly, to every existing role that grants `reports.shift.read_x` directly, archived roles included, and queues every store whose people were published for a republish, so no role sees less than before. In a blind-close store, `reports.shift.read_x` alone no longer shows the expected cash on an X before the blind count. Deploy the cloud before the edges: an edge reading a roster published before the migration withholds the figure until the republish lands."
---
- **A blind count stays blind even for people who read the X** (ADR-0315). In a store that counts
  blind, the cash a drawer should hold is now its own permission, `reports.shift.read_expected_cash`,
  apart from reading a shift's X. Anyone without it sees the expected cash on the X only once that
  shift's blind count is in. Managers and owners, and every existing role that read the X, keep
  seeing it as before.
