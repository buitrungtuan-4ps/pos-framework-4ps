---
kind: fixed
upgrade_note: "The cloud reads an optional `[database]` table (`request_connections`, `job_connections`, `wait_secs`, `request_statement_secs`, `job_statement_secs`) and now opens up to 28 PostgreSQL connections a node where it opened 16. On Kubernetes, point the readiness probe at `/ready` as `k8s/pos-cloud.yaml` does."
---
- **A cloud whose database stalls answers `503` instead of waiting without end.** A request waits at most 10
  seconds for a connection and 30 for a statement, and the background jobs have connections of their own.
  `GET /ready` says whether the database answers; `/health` still says only that the process is alive.
