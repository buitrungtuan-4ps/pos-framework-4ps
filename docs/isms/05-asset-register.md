# C5 — Asset register

> **Bản nháp do AI soạn — chờ người phụ trách ISMS duyệt.**
> *AI-drafted — awaiting review by the ISMS lead. Hardware serial numbers, accounts and named
> owners are kept outside the repository; this file lists asset classes and where each is recorded.*

**Status** Draft · **Owner** ISMS lead (to be appointed) · **Last reviewed** 2026-12-16

ISO/IEC 27001:2022 A.5.9–A.5.11. Classification per [topic policy §10](02-topic-policies.md).
Keys have their own register (A8); suppliers are in [05-supplier-register.md](05-supplier-register.md).

## Information

| Asset | Where it lives | Class | Owner (role) | Protection |
|---|---|---|---|---|
| Guests' and staff's personal data (names, phones, delivery addresses, tab labels) | Store databases (`subjects`, custom values), POS Cloud `subjects` | T1 | Legal / DPO | Outside events and logs; retention and masking; field encryption (A6); disk encryption (A5) |
| Sales events (bills, payments, shifts) | Store outbox (SQLite), NATS JetStream, PostgreSQL | T2 | Technology lead | Hash-chained; TLS in transit; encryption at rest (A2) |
| Configuration (menu, prices, settings, roles) | PostgreSQL, pushed to stores | T2 | Technology lead | Per-route permissions; audit log |
| Audit log | PostgreSQL (append-only by database grant) | T2 | ISMS lead | Append-only; backups |
| Supplier credentials (e-invoice, delivery, ERP) | PostgreSQL, sealed per tenant (XChaCha20-Poly1305) | T2 | Technology lead | Write-only from the console; key register |
| Store archives (backups of a store database) | Object storage (`.p4p`, sealed per store) | T2 | Technology lead | Encrypted on the store before upload (ADR-0124) |
| Cloud backups | Object storage, off-site copy | T2 | Technology lead | Encrypted before leaving the host (A3) |
| Source code, ADRs, docs | Code hosting (GitHub) | T3 (code) | Maintainers | Reviews, CI, branch protection (H5) |
| These ISMS documents | `docs/isms/` | T3 | ISMS lead | Document control (README) |

## Software

| Asset | Identifier | Owner (role) |
|---|---|---|
| POS Cloud | `pos-cloud` binary, compose deployment (`deploy/compose.yml`) | Technology lead |
| POS Console | `dashboard/`, served by POS Cloud | Technology lead |
| POS Store Server | `pos-edge` binary and service | Technology lead |
| POS App | `ui/`, served by POS Store Server | Technology lead |
| POS Desktop | `apps/pos-station` (`pos-station` binary) | Technology lead |
| POS Print Agent | `pos_print_agent` binary and service | Technology lead |
| POS QR Order | `/qr/` page, served by POS Cloud | Technology lead |
| Build and release pipeline | `.github/workflows/`, `deploy/release/` | Maintainers |

## Hardware and services (recorded outside the repository)

| Asset class | Register kept by | Minimum fields |
|---|---|---|
| Cloud hosts (one per region) | Technology lead | Provider, region, disk encryption on, backup target, admin accounts |
| POS Store Servers | Store operations (the console's device registry is the live list) | Store, serial, TPM 2.0, disk encryption state (A5), install date |
| Tills, kitchen displays, printers, card terminals | Store operations (console device registry) | Store, role, binding |
| Release signing hardware keys (two) | Release key holders | Holder, location, last rotation (A8) |
| Developer laptops | ISMS lead | Holder, disk encryption, screen lock |
| Accounts: code hosting, cloud provider, identity provider, DNS | ISMS lead | Owner, admins, MFA on, last review |
