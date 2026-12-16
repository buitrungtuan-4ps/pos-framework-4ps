# ADR-0276 — POS Cloud encrypts at rest, its backups before they leave, and its bus always

**Status** Accepted 2026-12-16 under the owner's approval of Phase 7 (2026-12-16) · **Owner** @maintainers-cloud ·
**Date** 2026-12-16 · Phase 7 (ISO plan A2, A3, A4; decision Q6) · Relates to [ADR-0044](0044-fork-and-deploy.md),
[ADR-0046](0046-backups-and-restore.md), [ADR-0089](0089-edge-event-bus-transport.md), [ADR-0090](0090-tls-postures.md)

## Context

POS Cloud runs PostgreSQL, NATS JetStream and Garage on one host (ADR-0044). Nothing says their
disk is encrypted. `deploy/backup.sh` ships a plain `pg_dump` off the box with rclone, to a
destination nobody has chosen yet (gate-register H10). NATS speaks TLS on its client port only when
a public certificate exists and the port is published; `pos_cloud` reaches it in plaintext over the
compose network, and on a first ACME deploy or under `TLS_MODE=external` the broker has no TLS at
all. The owner's plan asks for data encrypted wherever it is stored and wherever it travels; Q6
puts the off-site copy at another provider in the same country as the data.

## Options considered

1. **Document only.** Leaves the auditor's question (A.8.24, A.8.13, A.8.20) unanswered by evidence.
2. **Application-level encryption in PostgreSQL and Garage.** A large change, slower, and still
   leaves WAL, JetStream files and temporary files in the clear.
3. **Encrypt the volume, encrypt the backup with the tool already used to ship it, and give the bus
   a certificate in every posture** (chosen).

## Decision

1. **The cloud's data sits on an encrypted disk, and bootstrap checks it.** `deploy/bootstrap.sh`
   refuses to write anything unless the Docker data root and the deploy directory are on a
   dm-crypt (LUKS) device, found by walking `lsblk` from their mount's source device up to its
   parents. A cloud provider's own volume encryption cannot be seen from inside the VM, so the
   operator may attest it once with `DISK_ENCRYPTION=provider` (recorded in `secrets/caddy.env`
   beside the TLS posture, and printed on every run). `DISK_ENCRYPTION=none` is accepted only with
   `POS_ALLOW_UNENCRYPTED_DISK=1`, for a laptop or a test box, and prints a warning on every run.
   PostgreSQL, WAL archives, JetStream and Garage all live under the data root, so one encrypted
   volume covers them.
2. **Minimum TLS 1.2 at the ingress, said in configuration.** Every committed Caddyfile names
   `protocols tls1.2 tls1.3`; it is Caddy's default, written down so a change shows in review and a
   deploy test can assert it.
3. **Backups are encrypted before they leave the host.** `RCLONE_REMOTE` must name an rclone
   `crypt` remote (XSalsa20-Poly1305 with a key the operator holds), whose underlying remote is at
   another provider in the same country as the data (Q6). `backup.sh` refuses a non-crypt remote
   rather than shipping plaintext. The restore drill reads through the same crypt remote, so the
   nightly drill proves the backup decrypts. The crypt password and salt go into the key register
   (A8) and are kept offline as well as on the host, because a backup that only the dead host can
   decrypt is not a backup.
4. **The bus speaks TLS in every posture.**
   - With a public certificate in `secrets/tls` (ADR-0090), NATS serves it, as now, and the nats
     service also answers the cell's `DOMAIN` as a network alias on the compose `backend` network,
     so `pos_cloud` connects to `tls://…@DOMAIN:4222` inside the host and the hostname verifies.
   - Without one (a first ACME bring-up, or `TLS_MODE=external`), bootstrap creates a private CA
     once (`secrets/nats-ca/`, ECDSA P-256, 10 years) and a server certificate for `nats` signed by
     it (1 year, reissued by bootstrap when under 30 days remain), and NATS serves that. `pos_cloud`
     trusts it through a new optional `[nats] ca_file` key (additive; when absent the system roots
     are used, as now). The client port stays unpublished in this case, as ADR-0089 requires.
   - A `nats://` URL is refused by bootstrap's reconciliation of `cloud.toml`: plaintext is no
     longer a posture.
5. **Not changed.** Store servers still connect only outbound, with the public certificate; the
   private CA is never a client CA (ADR-0089, debate D25); no new crate (the CA is made with
   `openssl`, already on the host, and async-nats already accepts extra root certificates).

## Consequences

- **Upgrade:** an existing deployment's next `bootstrap.sh` run stops until the operator sets
  `DISK_ENCRYPTION` (to `provider` after checking the provider's console, or after moving the data
  to a LUKS volume) and points `RCLONE_REMOTE` at a crypt remote. Both are stated in the
  changelog's upgrade note and the deploy runbook.
- Encryption at rest costs nothing visible: AES-NI on the host CPU.
- One more secret to keep (the backup crypt key) and one more certificate to renew (the private
  NATS certificate), both in the key register.
