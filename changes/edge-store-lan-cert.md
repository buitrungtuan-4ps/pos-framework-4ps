---
kind: added
upgrade_note: The store server keeps a new secret in its vault, `store_lan_key`, and a public file `store-lan.json` in its state directory. pos-ports adds `SecretName::StoreLanKey` and two `CloudSync` methods with defaults (`activate_with_store_lan`, `renew_store_lan_intermediate`); an adapter that does not override them sends no key and renews nothing. Nothing is served over HTTPS yet.
---
- **The store server has its own store-LAN key and certificate (ADR-0281).** It makes a P-256 key
  once, sends only the public key with its activation code, and keeps the intermediate POS Cloud
  returns. It renews it over `/sync` when 60 days remain, and from it mints its own 90-day leaf for
  its private LAN addresses and `<host>.local`, offline. HTTPS itself follows in the next release.
