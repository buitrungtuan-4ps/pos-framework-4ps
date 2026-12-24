---
kind: security
---
- **The POS App trusts its store and moves to HTTPS.** On a store whose `store_lan_tls` node is
  `OFFERED` or `REQUIRED`, pairing starts with a *Trust this store* step: the store's certificate
  fingerprint to compare with POS Console → Devices, Android and iPhone/iPad steps, and a skip for
  managed (MDM) devices. A device that trusts the root moves to `https://` and `wss://`; a till
  already paired keeps its pairing. Under `OFFERED` an untrusted device keeps working over HTTP.
  Nothing changes for a store that is `OFF` (ADR-0281).
