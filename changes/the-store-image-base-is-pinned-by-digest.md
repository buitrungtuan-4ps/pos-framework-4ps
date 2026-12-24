---
kind: security
---
- **The store server's container image is built on a base pinned by digest** (security review I1,
  ISO plan B3). `deploy/edge-image/Dockerfile` names `debian:trixie-slim` by its digest, so a
  rebuild cannot take a different base, and Dependabot proposes the next digest weekly.
