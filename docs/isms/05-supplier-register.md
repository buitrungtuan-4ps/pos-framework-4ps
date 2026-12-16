# C5 — Supplier register

> **Bản nháp do AI soạn — chờ người phụ trách ISMS duyệt.**
> *AI-drafted — awaiting review by the ISMS lead. Contract terms are T1 and stay outside the
> repository; this register records only what is needed to manage the security of each supplier.*

**Status** Draft · **Owner** ISMS lead (to be appointed) · **Last reviewed** 2026-12-16

ISO/IEC 27001:2022 A.5.19–A.5.23; [topic policy §4](02-topic-policies.md). The suppliers below are
the kinds the repository integrates with; the operator fills in the actual company per row.

| Supplier (kind) | What it does | Data it receives | Integration in the repository | Needs a DPA | Certification asked for | Last assessed |
|---|---|---|---|---|---|---|
| Cloud provider (per region) | Hosts POS Cloud: compute, disk, network | Everything in POS Cloud (encrypted at rest, A2) | `deploy/` | Yes | ISO/IEC 27001 (27017/27018 preferred) | — |
| Off-site backup storage (another provider, same country) | Holds the encrypted backup copy | Encrypted backups only (A3) | `deploy/backup.sh` | Yes | ISO/IEC 27001 | — |
| Code hosting (GitHub) | Repository, CI runners, releases | Source code; no production secret | `.github/` | No (no personal data) | SOC 2 / ISO/IEC 27001 | — |
| Identity provider (Google Workspace) | Console single sign-on (B4) | Staff identity and email | (B4) | Yes | ISO/IEC 27001 | — |
| E-invoice provider (per country) | Issues legal e-invoices | Invoice data, buyer tax details | `crates/pos-providers`, `countries/vn` | Yes | Licensed by the tax authority | — |
| Delivery platforms (Ahamove, GrabExpress, …) | Delivery orders and couriers | Order lines; recipient name, phone, address | `crates/adapters/shipping-*` | Yes | Their own security statement | — |
| ERP (SAP, where used) | Accounting export | Sales totals | `crates/adapters/erp-sap` | Depends on content | — | — |
| Card payment terminal / acquirer | Card payments | Card data stays in the terminal; POS receives a reference (review C2) | country integrations | Yes | PCI DSS (P2PE preferred) | — |
| Email delivery (alerts, B6) | Sends alert emails | Alert text, staff email addresses | (B6) | Yes | ISO/IEC 27001 | — |
| DNS and certificate authority | Names and TLS certificates | Hostnames | Caddy (`deploy/`) | No | — | — |

## Rules

- A supplier receives data only once its row is complete and, where personal data is involved, its
  DPA is signed (GDPR Art. 28; Vietnam Decree 13/2023 for Vietnamese residents).
- A cross-border transfer needs a legal basis before data leaves the country of collection
  (gate-register L3).
- Each supplier is reviewed once a year and after any incident it is part of.
