# C1 — ISMS scope and interested parties

> **Bản nháp do AI soạn — chờ người phụ trách ISMS duyệt.**
> *AI-drafted — awaiting review and approval by the ISMS lead. The scope statement needs top
> management's signature.*

**Status** Draft · **Owner** ISMS lead (to be appointed) · **Last reviewed** 2026-12-16

## 1. Scope statement (clause 4.3)

> The design, development, release and operation of the POS platform by `[ORGANISATION]`'s
> technology team: the POS Cloud service and POS Console, the POS Store Server software and its
> over-the-air updates, POS App and POS Desktop, and the processes that build, sign and ship them.

A narrow first scope is recommended: it can be certified in 9–12 months and widened afterwards.

| In scope | Out of scope in the first cycle | Note |
|---|---|---|
| The team that develops and operates POS; the repository, CI/CD and release signing | Restaurant operations (kitchen, service, stock) | A store uses the devices; it does not build the system |
| POS Cloud infrastructure: PostgreSQL, NATS, S3-compatible storage, the network in front | The cloud provider's physical data centres | Inherited from the provider's own ISO/IEC 27001 certificate; keep a copy |
| POS Store Server machines at the software level: activation, updates, replacement | Each store's physical security | A minimum device rule applies: [topic policies](02-topic-policies.md) §7 |
| Integration suppliers: e-invoice, delivery platforms, code hosting | Group accounting and HR systems | Assessed under A.5.19–A.5.23 (the supplier register, C5) |

**Interfaces and dependencies.** POS Store Servers connect outbound only (AGENTS.md §1 rule 3);
the cloud never dials a store. Suppliers are reached over HTTPS through the vetted client
(`docs/security-review.md`). Each of these crossings is a boundary the risk register (C3) covers.

## 2. Internal and external issues (clause 4.1)

| Issue | Kind | Effect on the ISMS |
|---|---|---|
| Stores must sell with no internet (ADR-0001) | Internal | Data sits on store machines: disk encryption and device rules matter (A5, A6) |
| Configuration lives only in POS Cloud (ADR-0004) | Internal | POS Cloud is the crown jewel; its access control and backups are critical |
| Releases update every store over the air | Internal | Release signing custody is the highest-impact control (A1) |
| Personal-data law in each country served (VN Decree 13/2023, JP APPI, GDPR for EU residents) | External | Lawful basis, DPIA, cross-border transfer and retention (gate-register L1–L4, L6) |
| Tax and e-invoice law per country | External | Country packs; legal changes must reach stores on time |
| Card payments | External | PCI DSS applies once a card terminal is connected; P2PE terminals keep POS mostly out of scope |
| A small team, AI-assisted development | Internal | Segregation of duties and human review of sensitive changes (AGENTS.md §6, SECURITY.md) |

## 3. Interested parties and their requirements (clause 4.2)

| Party | Requirement relevant to information security | Addressed by |
|---|---|---|
| Top management of `[ORGANISATION]` | Certification; no loss of trading; no data breach | This ISMS; BCP (C7) |
| Store managers and staff | The till always sells; their own data is protected | Offline-first design; per-person permissions |
| Guests (customers) | Their personal data is used lawfully and kept safe | PII outside events (AGENTS.md §2); retention settings; DPIA (L2) |
| Franchisees and partners | Assurance before they run POS; their data separated | Tenant isolation (RLS); certification |
| Regulators and tax authorities | Lawful processing; correct legal invoices | Country packs; legal sign-off (L1–L7) |
| Card schemes and acquirers | PCI DSS where cards are taken | Card data never stored by POS (security-review §6) |
| Suppliers (cloud, e-invoice, delivery, code hosting) | Contracts, DPAs, secure integration | Supplier register (C5); topic policy §4 |
| Certification body | Evidence the ISMS runs | Records listed in C9 |
| The open-source community using the framework | Safe defaults; responsible disclosure | SECURITY.md; signed releases |

## 4. What top management decides

- Approve the scope statement (§1) and sign it.
- Appoint the ISMS lead and fund the ISMS (consultancy, pentest, certification fees).
- Choose the accredited certification body and the target dates.
