---
kind: changed
---
- **A new store's `config.toml` is shorter.** The wizard, the Windows installer and the appliance script no longer
  write a `[nats]` table into it. A new store sends its events to the cloud over HTTPS, as it did before. (ADR-0363)
