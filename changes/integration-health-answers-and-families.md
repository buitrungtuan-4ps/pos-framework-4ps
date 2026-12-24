---
kind: added
upgrade_note: "The admin API's integration run kinds gain `INTEGRATION_RUN_ANSWER_OUT` and its reasons gain `INTEGRATION_REASON_VENDOR_REFUSED`; additive, no migration (the kind is a text column) (ADR-0270)."
---
- **A store's answer to a delivery vendor shows in the connection's health.** Each accept, reject,
  ready or busy the cloud sends on is kept as a run of the vendor's connection, with its time and
  whether the vendor took it, never what was sent. Integrations now lists all six families; one with
  no provider yet says "Chưa có nhà cung cấp" instead of being hidden (ADR-0270).
