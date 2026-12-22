---
kind: added
upgrade_note: The store server gains `https_bind` (default `0.0.0.0:8443`) in `config.toml` and an additive route, `GET /api/pair/ca`, which is always on HTTP. Its heartbeat may carry `store_lan_devices`. Migration 0113 adds three nullable columns to `store_liveness`. Nothing listens on 8443 and nothing changes on HTTP while a store's `store_lan_tls.mode` is `OFF`, the default. Open 8443/tcp to the store's devices before a store moves to `OFFERED`.
---
- **A store server serves HTTPS on the store's network (ADR-0281).** When its `store_lan_tls`
  mode is `OFFERED` or `REQUIRED` and it holds a certificate, the store server opens an HTTPS port
  beside HTTP, with TLS 1.3 only and session resumption. `REQUIRED` narrows HTTP to pairing, the
  root download and a redirect.
- Devices download the root from `GET /api/pair/ca` (PEM, DER, an Apple profile, or JSON with the
  fingerprint).
- The console's store list shows how many devices still use HTTP.
- The tap-time gate now runs over HTTPS as well as HTTP, and `POS_EDGE_TLS=1` replays the till over
  HTTPS.
