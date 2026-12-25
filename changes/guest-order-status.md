---
kind: added
upgrade_note: New optional `status_streams_max` in the `[guest_qr]` table of `cloud.toml` (default 2000). Four new `qr` settings with defaults (`status_shows_reason` on, `status_poll_secs` 5, `status_stream_idle_secs` 300, `status_streams_per_store` 50); nothing to set.
---
- **A guest can follow the QR order they sent** (ADR-0317). `GET /v1/qr/order_status` and its
  server-sent-events stream say whether the order is received, accepted, sent to the kitchen or
  refused, with the refusal reason's name in the guest's language where the store shows it. The
  stream is bounded per store and per replica; past a bound the page reads the status instead.
