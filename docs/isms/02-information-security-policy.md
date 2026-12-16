# C2 — Information security policy

> **Bản nháp do AI soạn — chờ người phụ trách ISMS duyệt.**
> *AI-drafted — awaiting review by the ISMS lead. In force only once signed by top management.*

**Status** Draft · **Owner** ISMS lead (to be appointed) · **Last reviewed** 2026-12-16 ·
**Signed by** (top management, name and date)

## 1. Purpose

`[ORGANISATION]` protects the confidentiality, integrity and availability of the information it
handles in building and operating POS: its guests' and staff's personal data, its stores' sales
and configuration, its suppliers' credentials, and its own source code and release keys.

## 2. Commitments (clause 5.2)

Top management commits to:

1. **Meet the requirements** that apply: the law of each country served, contracts, and ISO/IEC
   27001:2022.
2. **Set information security objectives** each year, measured and reported at the management
   review (C9). Starting objectives:
   - no store loses trading because of a security control (the till always sells, ADR-0001);
   - every release signed outside CI by a named key holder (ADR on release signing, A1);
   - data encrypted at rest and in transit everywhere it is stored or travels (the A-series plan);
   - every access right reviewed at least every quarter (B5);
   - every security incident closed with a post-mortem within 10 working days (C6).
3. **Keep improving** the ISMS through internal audit, management review and corrective action.
4. **Provide the resources**: an appointed ISMS lead, time for the team, and budget for an
   independent pentest and certification.

## 3. Principles

- **Least privilege and per-person accountability.** Every person signs in as themselves; roles
  grant only what a job needs; every change is audited (ADR-0158, ADR-0266).
- **Secure by design, decided in writing.** A change to a security boundary, cryptography,
  personal data or a port needs an ADR before code (AGENTS.md §7).
- **Personal data minimised.** Events carry a `subject_id`, never personal data; logs never carry
  it; retention is configured, and erasure never rewrites history (AGENTS.md §2).
- **Defence in depth.** Encryption at rest and in transit, signed updates, canary rings and
  automatic rollback, offline-first stores.
- **Humans decide what AI cannot.** AI may draft and, under the owner's written authorisation,
  merge on green CI; a change to keys, cryptography or permissions needs a human reviewer
  (Phase 7 decision Q5).

## 4. Roles

| Role | Responsibility |
|---|---|
| Top management | Signs this policy and the scope, funds the ISMS, chairs the management review |
| ISMS lead | Runs the ISMS: risk register, SoA, internal audit programme, document control |
| Release key holders (two, named in the key register) | Sign releases offline; rotate keys yearly |
| Maintainers / code owners | Review and merge changes; own the repository's rules |
| Every person in scope | Follows the policies; reports incidents and weaknesses at once |

## 5. Topic policies

The topic-specific policies (A.5.1) are in [02-topic-policies.md](02-topic-policies.md). They are
approved by the ISMS lead and reviewed yearly.

## 6. Breaches of this policy

A breach is handled as an incident (C6) and, where a person acted deliberately, through
`[ORGANISATION]`'s disciplinary process (A.6.4).
