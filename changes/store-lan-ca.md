---
kind: added
---
- **POS Cloud can build the deployment's own store-LAN certificate authority.** A root per
  deployment and a name-constrained intermediate per store server (private addresses and `.local`
  only), the first step of HTTPS on the store LAN (ADR-0281). Not wired to activation yet. The
  build gains `rcgen` (ring backend), `yasna` and `pem`, and `pos-cloud` now names `time` directly.
