---
kind: removed
upgrade_note: The event bus (NATS) is gone from the cloud, the store and the deploy files (ADR-0363). A cloud.toml with a [nats] table or alert_jetstream_capacity_percent, a store's config.toml with a [nats] table, and a store's env file with POS_EDGE_NATS_URL are refused at start with a message that names the record. A store installed by an earlier release has the [nats] table in its config.toml: delete it (the header and the stream and subject lines) and restart the store before the update, or the update is refused and the store stays on its old release. NATS_PUBLIC and port 4222 are no longer used. On a cloud box set up before this release, remove the old container with "docker compose rm --stop --force nats" and its data with "docker volume rm" and the name that "docker volume ls" lists ending in _natsdata, and delete secrets/nats.conf.
---
- **A cell runs one service less, and a store has nothing to choose.** Every store sends its events over HTTPS with its
  own credential, as it does by default. The message broker, its port, its fleet-wide token and the alert on its fill
  are removed. (ADR-0363)
