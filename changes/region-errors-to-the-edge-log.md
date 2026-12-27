---
kind: added
upgrade_note: A new edge route, `POST /api/region_errors` (ADR-0335), for a paired device with no person signed in needed; additive under ADR-0111. No migration, permission, setting or default changes.
---
- **The edge's log can hear which parts of a till's screen failed to draw.** `POST /api/region_errors`
  takes a till's minute of counts in closed fields (release, device class, the minute's start, at
  most 16 component ids from the release's catalogue with counts of 1 to 10,000; body at most
  2 KiB, unknown fields refused), holds no personal data, and never logs the caller's device. The
  edge sums at most 32 keys and writes one `INFO` line a minute per region, release and device
  class to its existing log, plus one overflow count (ADR-0335).
