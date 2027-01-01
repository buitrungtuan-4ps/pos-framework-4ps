---
kind: changed
upgrade_note: Update the cloud before the stores. A store of this release sends its larger batches of events compressed, which an older cloud refuses; they wait in the store and nothing is lost, but they do not reach the cloud until it is updated. A store now holds one long connection to the cloud instead of opening one for each request, over HTTP/2 where the cloud's proxy offers it (Caddy does). A firewall or load balancer in between must allow a connection that stays open. Nothing has to be configured.
---
- **The link between a store and the cloud is faster and lighter.** A store keeps one connection and sends its sales
  compressed: a sale's batch takes under half the time on a slow line, and a store's traffic falls by about 70%. A
  connection that dies without a word is noticed within 10 seconds, and where the cloud has several servers the store
  moves to the next by itself. (ADR-0386)
