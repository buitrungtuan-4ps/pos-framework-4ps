---
kind: added
upgrade_note: "The event bus no longer carries the configuration wake (`pos.store.<store_id>.config`), and the `config_wake` background task is gone from the cloud's health. `GET /sync/stores/{store_id}/orders` gains the optional query parameter `told_config_version_id` and, with it, the response header `pos-config-version-id`. A store or a cloud from before this release keeps the 30-second poll, and so does a store key without `relay_orders`. No protocol version change."
---
- **A published change reaches every store in about a second, with no message broker.** The store
  hears of it on the order request it already holds open to the cloud, whether or not it takes orders
  that way, and then pulls its configuration as before. Until now a store without the event bus
  waited for its 30-second poll. Where a cell runs several nodes, a store held by another node hears
  within five seconds. (ADR-0376)
