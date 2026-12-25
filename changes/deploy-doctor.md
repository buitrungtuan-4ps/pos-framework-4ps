---
kind: added
---
- **`deploy/doctor.sh` checks a VPS before the cloud is deployed to it.** Read-only: it checks
  Docker and the Compose plugin, memory, disk, the clock, root or passwordless sudo, that `DOMAIN` is
  a bare host name resolving to the box, what the chosen `TLS_MODE` needs, and that `:80`/`:443` are
  free, and prints the fix beside each problem. With no `DOMAIN` it suggests the box's own
  `sslip.io` name (`deploy/README.md`, `docs/deploy-runbook.md`).
