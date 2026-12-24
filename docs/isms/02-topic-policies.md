# C2 — Topic-specific policies

> **Bản nháp do AI soạn — chờ người phụ trách ISMS duyệt.**
> *AI-drafted — awaiting review and approval by the ISMS lead.*

**Status** Draft · **Owner** ISMS lead (to be appointed) · **Last reviewed** 2026-12-16

Twelve short policies (ISO/IEC 27001:2022 A.5.1). Each states the rule and where the repository
already enforces it; the ISMS lead fills in what lives outside the repository.

## 1. Access control (A.5.15–A.5.18, A.8.2–A.8.5)

- Every person has their own account; shared accounts are forbidden, except the break-glass
  accounts kept for an identity-provider outage.
- POS Console sign-in goes through the organisation's identity provider (single sign-on, OIDC);
  break-glass accounts keep a password and TOTP (Phase 7 decision Q4). Today: Argon2id + mandatory
  TOTP (`docs/security-review.md`).
- Rights follow roles; a role grants only what the job needs. Store staff sign in at the till with
  their own code and PIN (ADR-0158).
- Access is granted on a recorded request, removed on the day a person leaves (C8), and reviewed
  every quarter from the access-review report (B5).
- Privileged actions (super-admin, `reset_admin`) need a second person (GitHub Environment with a
  required reviewer, gate-register H4).

## 2. Cryptography (A.8.24)

- Only the algorithms the repository already uses: XChaCha20-Poly1305 for data at rest, Argon2id
  for passwords, Ed25519 (minisign) for release signatures, TLS 1.2 or later in transit. No
  home-made cryptography.
- Data is encrypted wherever it is stored and wherever it travels (A2–A7).
- Every key is in the key register (A8) with its holder, rotation period and loss procedure.
- Release signing keys never touch CI or a server; two named people hold them; they rotate yearly
  (Phase 7 decision Q1).

## 3. Backup (A.8.13)

- POS Cloud's database is backed up continuously (WAL) and the backup is encrypted before it leaves
  the host (A3).
- One copy is held off-site, at another provider in the same country as the data (Phase 7 decision
  Q6).
- A restore of the encrypted backup is drilled every night and its result kept; a failed drill is
  an incident.
- Store servers send sealed (encrypted) archives to POS Cloud on their own schedule (ADR-0124).

## 4. Suppliers and cloud services (A.5.19–A.5.23)

- Every supplier that touches data in scope is in the supplier register (C5), with its contract,
  data-processing agreement where personal data is involved, and last assessment date.
- A new supplier is assessed before it receives data; a cloud provider must hold ISO/IEC 27001.
- Integrations are reached only over HTTPS, through the SSRF-vetted client, with credentials sealed
  per tenant and never shown again.

## 5. Information security incidents (A.5.24–A.5.28, A.6.8)

- Anyone who sees a possible incident reports it at once to the ISMS lead (C6 gives the channel).
- First action: contain (disable the affected integration or endpoint per tenant), preserve logs
  and audit records, then investigate (SECURITY.md).
- Severity, roles, notification duties and the post-mortem follow the incident plan (C6).

## 6. Secure development (A.8.25–A.8.33)

- The rules in AGENTS.md are the development policy: CI must be green; additive changes only to
  published contracts; an ADR before any security, cryptography, PII or protocol change.
- Every change is reviewed. AI-assisted changes carry the `ai-assisted` label; changes to keys,
  cryptography or permissions need a human reviewer before merge (Q5).
- Dependencies are checked by `cargo-deny` on every pull request; Dependabot runs weekly.
- Releases are signed offline and ship an SBOM (B2); updates roll out in canary rings with
  self-test and automatic rollback.

## 7. Devices and store machines (A.7.8–A.7.14, A.8.1)

- A POS Store Server has a TPM 2.0 chip and full-disk encryption (BitLocker on Windows, LUKS bound
  to TPM2 on Linux). A store whose server does not report both cannot activate; an existing store
  gets a red warning on the console and 90 days to fix it; selling is never blocked (Q2).
- The server stands in a locked place where possible, on a UPS; screens lock when unattended.
- A machine leaving service is wiped (disk encryption key destroyed) before disposal or reuse.
- Developer laptops have disk encryption, a screen lock and up-to-date software.

## 8. Remote working (A.6.7)

- Work from outside the office uses `[ORGANISATION]`'s accounts and encrypted devices only.
- No production secret is copied to a personal device. Agents and automation never need
  production credentials (AGENTS.md §8).

## 9. Logging and monitoring (A.8.15–A.8.17)

- The audit log is append-only at the database level; store events are hash-chained.
- No personal data in logs or events.
- Operational logs are kept for the configured retention period (B6); alerts reach an on-call
  person by email (B6).
- Clocks are synchronised (SNTP); drift is measured.

## 10. Information classification and transfer (A.5.12–A.5.14)

- Classes: **T1 Restricted** (personal data, payment data, supplier contracts), **T2
  Confidential** (pricing models, vendor margins, operational playbooks, keys), **T3 Internal**
  (plans, these documents). Unclear means T2.
- T1 never appears in tickets, chats or the repository; examples use fake data.
- Information leaves `[ORGANISATION]` only over encrypted channels and only as its class allows.

## 11. Privacy and personal data (A.5.34)

- A lawful basis is recorded before personal data is processed; a DPIA is done for customer
  analytics; cross-border transfers need a legal basis (gate-register L1–L4, L6).
- Data-subject requests are escalated to the Data Protection contact and never fulfilled
  automatically (ADR-0076).
- Personal fields on store machines are encrypted field by field (A6) in addition to disk
  encryption.

## 12. Acceptable use

- Company systems are used for company work; no attempt to bypass a control, an access check or
  anonymisation.
- Report a lost device, a suspected phishing message or a leaked secret at once (§5).
