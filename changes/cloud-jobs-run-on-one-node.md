---
kind: added
upgrade_note: Each pos_cloud node now holds one more PostgreSQL connection, for its background jobs' leases, and starts those jobs one lease after it boots (20 seconds by default) rather than at once. The optional `[job_lease]` table in cloud.toml sets `heartbeat_secs` (5) and `lease_secs` (20); a lease shorter than two heartbeats refuses the boot. The connection must reach PostgreSQL directly or through a session-mode pooler, never a transaction-mode one. Nothing needs changing on a cell that runs one node.
---
- **More than one `pos_cloud` node can run over one database.** Every node serves; each background
  job (the ingest cursor, the rollup projector, the retention sweeps, the webhook dispatcher, the
  alert evaluator, scheduled publishes, the people republisher, the e-invoice submitter and the key
  re-seal pass) runs on exactly one node, the one holding its PostgreSQL lease, and another node
  takes it over within about 25 seconds when that one dies. Nodes started together migrate one
  after the other instead of racing. The log says which node runs which job. (ADR-0309)
