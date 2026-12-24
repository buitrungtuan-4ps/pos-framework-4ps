---
kind: added
upgrade_note: Migration 0111 adds three nullable columns to store_liveness. Two cloud.toml settings, alert_store_disk_free_percent (default 10) and alert_store_disk_free_mib (default 2048), set when the new store_disk_low alert fires. An older store server sends no disk reading and raises nothing.
---
- **The cloud warns before a store's disk fills.** The store server reports the free space of the
  volume holding its database on every heartbeat; the cloud raises `store_disk_low` (a warning
  below 10% or 2 GiB, critical below half of either) to the console, the webhook and email, and the
  Fleet screen shows each store's free disk (ADR-0284).
