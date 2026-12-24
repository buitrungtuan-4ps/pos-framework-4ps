---
kind: added
upgrade_note: Migration 0112 adds the tables `store_lan_roots` and `store_lan_intermediates` (cloud role only, row-level security on). `/activate` and `/claim/{claim_id}/collect` take an optional `store_lan_public_key` and may answer an optional `store_lan`; `POST /sync/stores/{store_id}/store-lan-intermediate` and `GET /admin/store-lan-tls` are new. The settings register gains `store_lan_tls.mode`, default `STORE_LAN_TLS_MODE_OFF`, so nothing changes for any store until it is set. A cloud with no environment key issues nothing and every store server serves HTTP as before. `PROTOCOL_VERSION` is unchanged: every wire change is additive (ADR-0024). After upgrading, add `--store-lan-root` to the next `pos-cloud keys bundle` once the first store server has been activated, so the bundle holds the root (K21).
---
- **POS Cloud is the deployment's store-LAN certificate authority (ADR-0281).** The root is made
  on first need, its private key sealed under the environment key, and handed over in the key bundle
  with `pos-cloud keys bundle --store-lan-root`. A store server that sends its public key at
  activation, at a claim, or over `/sync` when 60 days remain gets a name-constrained intermediate.
  The Keys screen lists the root as K21, and `GET /admin/store-lan-tls` gives the console the root's
  fingerprint and each store's `store_lan_tls` mode and intermediate expiry. Rollout is the new
  `store_lan_tls.mode` setting, `OFF` by default.
