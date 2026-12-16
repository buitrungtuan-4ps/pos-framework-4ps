# C4 — Statement of Applicability (ISO/IEC 27001:2022 Annex A)

> **Bản nháp do AI soạn — chờ người phụ trách ISMS duyệt.**
> *AI-drafted — awaiting review by the ISMS lead. Evidence was read from the repository on
> 2026-12-16; anything outside the repository (HR, contracts, offices) is marked Planned until
> the ISMS lead records it.*

**Status** Draft · **Owner** ISMS lead (to be appointed) · **Last reviewed** 2026-12-16 · **Version** 0.1

All 93 controls. **Applicable**: Y or N, with the reason for an exclusion. **Status**: Implemented,
Partly or Planned. **Evidence** points at the repository; **Gap / plan** names the Phase 7 item (A1–A8,
B1–B8, C1–C10) or the human gate (`docs/gate-register.md`) that closes it. Risks are in
[03-risk-register.md](03-risk-register.md).

| Control | Title | Applicable | Status | Evidence | Gap / plan |
|---|---|---|---|---|---|
| A.5.1 | Policies for information security | Y | Partly | SECURITY.md, AGENTS.md, [C2](02-information-security-policy.md) | Signature by top management |
| A.5.2 | Information security roles and responsibilities | Y | Partly | C2 §4, MAINTAINERS.md | Appoint the ISMS lead; name maintainers |
| A.5.3 | Segregation of duties | Y | Partly | A human merges; human reviewer for keys, crypto and permissions (Q5); break-glass needs a second person (H4) | B1, B8 |
| A.5.4 | Management responsibilities | Y | Planned | C2 §2 | Management review (C9) |
| A.5.5 | Contact with authorities | Y | Planned | — | ISMS lead lists the authorities per country (data protection, tax) |
| A.5.6 | Contact with special interest groups | Y | Planned | RustSec advisories via cargo-deny | Record the groups followed |
| A.5.7 | Threat intelligence | Y | Partly | cargo-deny advisories each PR; Dependabot weekly | Recorded threat review each quarter |
| A.5.8 | Information security in project management | Y | Implemented | ADR before any security, crypto, PII or protocol change (AGENTS.md §7) | — |
| A.5.9 | Inventory of information and other associated assets | Y | Partly | Device registry in the console; repository map | Asset register (C5); key register (A8) |
| A.5.10 | Acceptable use of information and other associated assets | Y | Partly | [Topic policy §12](02-topic-policies.md) | Approval |
| A.5.11 | Return of assets | Y | Planned | — | Leaver checklist (C8) |
| A.5.12 | Classification of information | Y | Partly | T1/T2/T3 in docs/security-review.md; topic policy §10 | Approval |
| A.5.13 | Labelling of information | Y | Partly | Classification line in document headers | Label rule outside the repository |
| A.5.14 | Information transfer | Y | Partly | HTTPS only to suppliers; topic policy §10 | Transfer rules for people |
| A.5.15 | Access control | Y | Implemented | Per-route and per-person permissions (ADR-0158, ADR-0266); RLS | Quarterly review (B5) |
| A.5.16 | Identity management | Y | Partly | Accounts per person; Argon2id + TOTP | SSO via OIDC (B4) |
| A.5.17 | Authentication information | Y | Partly | Argon2id; mandatory TOTP; PIN per person at the till | SSO (B4); break-glass custody |
| A.5.18 | Access rights | Y | Partly | Roles and presets; every change audited | Exportable access review (B5) |
| A.5.19 | Information security in supplier relationships | Y | Partly | SSRF-vetted client; sealed vendor secrets | Supplier register (C5) |
| A.5.20 | Addressing information security within supplier agreements | Y | Planned | — | Contracts and DPAs per supplier |
| A.5.21 | Managing information security in the ICT supply chain | Y | Partly | cargo-deny, actions pinned by SHA, vendored code untouched | SBOM (B2) |
| A.5.22 | Monitoring, review and change management of supplier services | Y | Partly | Integration health screen (runs per connection) | Yearly supplier review |
| A.5.23 | Information security for use of cloud services | Y | Partly | Cloud provider certificate inherited (C1) | Record the provider's certificate |
| A.5.24 | Incident management planning and preparation | Y | Partly | SECURITY.md breach steps | Incident plan (C6) |
| A.5.25 | Assessment and decision on information security events | Y | Planned | — | Severity matrix (C6) |
| A.5.26 | Response to information security incidents | Y | Partly | Per-tenant disable of an integration or endpoint | C6 |
| A.5.27 | Learning from information security incidents | Y | Partly | Root-cause fixes recorded in PRs | Post-mortem template (C6) |
| A.5.28 | Collection of evidence | Y | Partly | Append-only audit log; hash-chained events | Evidence handling in C6 |
| A.5.29 | Information security during disruption | Y | Partly | Offline-first stores (ADR-0001) | BCP (C7) |
| A.5.30 | ICT readiness for business continuity | Y | Partly | Machine replaced in 5–10 minutes (ADR-0003); nightly restore drill | Approved RTO/RPO (C7); off-site backup (A3) |
| A.5.31 | Legal, statutory, regulatory and contractual requirements | Y | Partly | Country packs; gate register L1–L8 | Legal register per country |
| A.5.32 | Intellectual property rights | Y | Partly | cargo-deny licence policy | Licence decision for a community framework (ADR-0274) |
| A.5.33 | Protection of records | Y | Implemented | Append-only audit log at the database level; events immutable | — |
| A.5.34 | Privacy and protection of PII | Y | Partly | PII outside events and logs; retention settings; subject tooling (ADR-0076) | DPIA, lawful basis (L1–L6); field encryption (A6) |
| A.5.35 | Independent review of information security | Y | Planned | docs/security-review.md (internal) | Independent pentest (C10); internal audit (C9) |
| A.5.36 | Compliance with policies, rules and standards for information security | Y | Implemented | CI enforces AGENTS.md rules on every PR | — |
| A.5.37 | Documented operating procedures | Y | Implemented | docs/deploy-runbook.md, docs/release-runbook.md, guides | — |
| A.6.1 | Screening | Y | Planned | — | HR process (C8) |
| A.6.2 | Terms and conditions of employment | Y | Planned | — | Security clause in contracts (C8) |
| A.6.3 | Information security awareness, education and training | Y | Planned | — | Training plan and test (C8) |
| A.6.4 | Disciplinary process | Y | Planned | — | HR process (C8) |
| A.6.5 | Responsibilities after termination or change of employment | Y | Planned | — | Leaver checklist (C8) |
| A.6.6 | Confidentiality or non-disclosure agreements | Y | Planned | — | NDA template (C8) |
| A.6.7 | Remote working | Y | Partly | Topic policy §8 | Approval |
| A.6.8 | Information security event reporting | Y | Partly | SECURITY.md reporting channel | Staff channel (C6) |
| A.7.1 | Physical security perimeters | Y | Planned | Cloud data centres inherited | Office perimeter rule |
| A.7.2 | Physical entry | Y | Planned | Inherited for data centres | Office entry rule |
| A.7.3 | Securing offices, rooms and facilities | Y | Planned | — | Office rule |
| A.7.4 | Physical security monitoring | Y | Planned | Inherited for data centres | Office rule |
| A.7.5 | Protecting against physical and environmental threats | Y | Partly | UPS recommended for store servers | Office rule |
| A.7.6 | Working in secure areas | N | Excluded | No secure area in scope (data centres inherited) | Reassess if a server room is added |
| A.7.7 | Clear desk and clear screen | Y | Partly | Till sign-out and lock | Office rule |
| A.7.8 | Equipment siting and protection | Y | Partly | Topic policy §7 (locked place, UPS) | Store checklist |
| A.7.9 | Security of assets off-premises | Y | Partly | Store servers: TPM-sealed secrets | Full-disk encryption enforced (A5) |
| A.7.10 | Storage media | Y | Partly | Encrypted store archives (ADR-0124) | Encryption at rest (A2, A5) |
| A.7.11 | Supporting utilities | Y | Partly | Offline-first; UPS recommended | — |
| A.7.12 | Cabling security | Y | Partly | Wired network recommended for the store server | Store checklist |
| A.7.13 | Equipment maintenance | Y | Partly | Over-the-air updates with rollback | Hardware maintenance record |
| A.7.14 | Secure disposal or re-use of equipment | Y | Planned | — | Wipe procedure (key destruction), topic policy §7 |
| A.8.1 | User endpoint devices | Y | Partly | Device pairing and binding; kiosk mode | Kiosk lockdown (K2); laptop rule |
| A.8.2 | Privileged access rights | Y | Partly | Super-admin and break-glass through a reviewed GitHub Environment (H4) | Privileged-access record |
| A.8.3 | Information access restriction | Y | Implemented | RLS on every tenant table; per-person permissions | — |
| A.8.4 | Access to source code | Y | Partly | Repository access by GitHub accounts | Branch protection, CODEOWNERS (H5, H16) |
| A.8.5 | Secure authentication | Y | Partly | Argon2id, mandatory TOTP, revocable sessions | SSO (B4) |
| A.8.6 | Capacity management | Y | Partly | docs/capacity-and-reliability.md | Store disk-space alert (B8) |
| A.8.7 | Protection against malware | Y | Partly | Signed updates only; minimal store image | Endpoint protection on office machines |
| A.8.8 | Management of technical vulnerabilities | Y | Partly | cargo-deny, Dependabot | Pentest (C10); image digest pin (B3) |
| A.8.9 | Configuration management | Y | Implemented | All configuration in the cloud, pushed down (ADR-0004); version pins | — |
| A.8.10 | Information deletion | Y | Partly | Retention and masking settings; subject erasure without rewriting events | Deletion record |
| A.8.11 | Data masking | Y | Partly | Masking after retention; no PII in logs | Field encryption (A6) |
| A.8.12 | Data leakage prevention | Y | Partly | No PII in events or logs (CI and review) | — |
| A.8.13 | Information backup | Y | Partly | WAL, sealed store archives, nightly restore drill | Encrypted cloud backup off-site (A3) |
| A.8.14 | Redundancy of information processing facilities | Y | Partly | Stores sell offline; cells per country | Cloud redundancy decision (C7) |
| A.8.15 | Logging | Y | Implemented | Append-only audit log; hash-chained events | Log retention as configuration (B6) |
| A.8.16 | Monitoring activities | Y | Partly | Alerts on the console; fleet view | Email alert channel (B6) |
| A.8.17 | Clock synchronization | Y | Implemented | SNTP with drift measured | — |
| A.8.18 | Use of privileged utility programs | Y | Partly | Admin CLI actions audited | Record who may run them |
| A.8.19 | Installation of software on operational systems | Y | Implemented | Signed OTA only, canary rings, self-test and rollback | — |
| A.8.20 | Networks security | Y | Partly | TLS to the cloud and suppliers | TLS for NATS (A4) and the store LAN (A7); firewall (H12) |
| A.8.21 | Security of network services | Y | Partly | TLS posture chosen explicitly (TLS_MODE) | Minimum TLS version check (A2) |
| A.8.22 | Segregation of networks | Y | Partly | Staff and guest Wi-Fi separated (store guide) | Store checklist |
| A.8.23 | Web filtering | N | Excluded | Store servers call only POS Cloud; no browsing in scope | Reassess for office machines |
| A.8.24 | Use of cryptography | Y | Partly | XChaCha20-Poly1305, Argon2id, minisign, TLS | Crypto policy and key register (A8); A1–A7 |
| A.8.25 | Secure development life cycle | Y | Implemented | AGENTS.md; CI preflight; ADRs | — |
| A.8.26 | Application security requirements | Y | Partly | Security review per surface | Close G1, K2, V1, V2 (B7) |
| A.8.27 | Secure system architecture and engineering principles | Y | Implemented | Ports and adapters; outbound-only stores; docs/design-principles.md | — |
| A.8.28 | Secure coding | Y | Implemented | No unwrap or unsafe in the core; clippy -D warnings; gitleaks | SBOM (B2) |
| A.8.29 | Security testing in development and acceptance | Y | Partly | Contract tests, replays, security tests in CI | Independent pentest (C10) |
| A.8.30 | Outsourced development | Y | Partly | AI-assisted PRs labelled and reviewed as any other | Merge rule aligned (B1) |
| A.8.31 | Separation of development, test and production environments | Y | Implemented | Demo and simulator with fake data; production credentials never needed (AGENTS.md §8) | — |
| A.8.32 | Change management | Y | Partly | PR, CI, ADR, changes/, canary rings | Release signing outside CI (A1); branch protection (B8) |
| A.8.33 | Test information | Y | Implemented | Fake data only in tests and demos | — |
| A.8.34 | Protection of information systems during audit testing | Y | Planned | — | Pentest rules of engagement (C10) |

**Totals:** 15 implemented · 57 partly · 19 planned · 2 excluded (A.7.6, A.8.23).
