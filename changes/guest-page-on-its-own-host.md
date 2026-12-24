---
kind: security
upgrade_note: Optional and off by default. To serve the guest page on its own host, point a second DNS name at the cloud and deploy with GUEST_DOMAIN set; bootstrap.sh writes it to secrets/caddy.env and guest_host to secrets/cloud.toml. GET /admin/floor/qr gains an optional guest_origin field (additive).
---
- **The guest QR page can be served on a host of its own.** With `GUEST_DOMAIN` set, that host
  serves only the guest page and its API, the console's host redirects `/qr/` there (codes already
  printed keep working), the console prints new codes with the guest host, and a console write from
  the guest origin is refused. A script-injection bug in the guest page can then no longer act on
  the console (security finding G1, ADR-0283).
