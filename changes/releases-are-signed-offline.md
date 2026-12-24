---
kind: security
upgrade_note: Nothing changes for a running store. Release operators: ADR-0275 moves release signing out of CI to two named key holders signing offline; the release-runbook gains the procedure, and the release workflow change it needs is the owner's to apply, after which the MINISIGN_SECRET_KEY secret is deleted and its key retired.
---
- **Releases are to be signed offline by two named key holders** (ADR-0275). Each holds one
  minisign key on an air-gapped machine or a hardware key; both public keys are trusted by every
  store server, so either can sign; each rotates yearly. `SECURITY.md` and `MAINTAINERS.md` now agree
  with the engineering guide, and CI signing is recorded as a known exception until the workflow
  changes.
