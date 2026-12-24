---
kind: added
---
- **Every route declares who may call it, and CI fails when one does not.** `cargo xtask
  permissions-declared`, part of `just preflight` and the pull-request checks, reads the committed
  OpenAPI documents. It fails on any operation that does not name a permission (`x-permission`, or
  `self` for a console route that acts on the caller's own session), a key scope, a public reason,
  or, on the edge, `x-any-signed-in-person` with a reason. The ten console self-service routes and
  the 37 edge reads that any signed-in person may call now declare it; the one route left is listed
  with its reason (ADR-0294 decision 3).
