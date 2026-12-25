---
kind: added
upgrade_note: Guest menu reads no longer count against `qr.per_table_limit` (10 a minute by default); they count against the new `qr.guest_reads_per_window` (default 120) in the same `rate_window_secs`. A store that relied on the order limit to throttle menu reads sets the new value.
---
- **Three settings shape the guest's QR menu** (ADR-0316). `qr.sold_out_display` shows a dish the
  store cannot sell now greyed and marked sold out (the default) or hides it;
  `qr.menu_refresh_secs` (default 30) tells an open page how often to re-read the menu, carried in
  the menu answer as `refresh_secs`; `qr.guest_reads_per_window` (default 120) is the per-table read
  budget, apart from the order limit.
