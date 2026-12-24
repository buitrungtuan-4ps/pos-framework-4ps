# C11 — OWASP ASVS 4.0.3 Level 2 self-assessment

> **Bản nháp do AI soạn — chờ người phụ trách ISMS duyệt.**
> *AI-drafted — awaiting review by the ISMS lead. The evidence was read from the repository on
> 2026-12-23. It is a starting point for the pentest (C10), not a certificate.*

**Status** Draft · **Owner** ISMS lead (to be appointed) · **Last reviewed** 2026-12-23 · **Version** 0.1

This page assesses each ASVS 4.0.3 chapter at Level 2 against the three HTTP surfaces: the console
API (`/admin`), the partner API (`/v1`) with the store-box sync (`/sync`), and the store server's API
(`/api`). The status is **Met** (each L2 requirement of the chapter is covered and the evidence is
named), **Partly** (named gaps remain), or **N/A**. It is assessed per chapter, not per requirement;
a per-requirement sheet comes when the ISMS lead adopts this page.

| Chapter | Status | Evidence | Gap / plan |
|---|---|---|---|
| V1 Architecture, design and threat modelling | Partly | Ports and adapters; outbound-only stores; ADR before any security, crypto, PII or protocol change (AGENTS.md §7); security reviews per surface ([security-review.md](../security-review.md)) | A written threat model per surface; owner sign-off (C4 A.5.8) |
| V2 Authentication | Met (console) · Partly (store) | Console: Argon2id passwords, mandatory TOTP, one-time recovery codes, sign-in throttled per IP before the hash (`pos-cloud-api/src/auth/rate_limit.rs`); store: PIN with lockout, approver PIN for flagged acts (ADR-0158) | Store PINs are short by design (length is a setting); SSO for the console (B4) |
| V3 Session management | Met | Session cookie host-only, `HttpOnly`, `Secure`, `SameSite=Strict`, sliding idle TTL; sessions listed and revocable (`/admin/sessions`); the till's idle lock is a setting (ADR-0160) | — |
| V4 Access control | Partly | Every `/admin` route declares `x-permission`, held to its handler by a test (`openapi_security.rs`); `/v1` and `/sync` name their key scope; store acts decided by each person's permissions (ADR-0158); deny by default in both catalogues | 37 edge reads need only a signed-in person; a `403` does not name the missing permission; no country or area scope — ADR-0294 (proposed) |
| V5 Validation, sanitisation and encoding | Met | Typed request bodies; ids parsed as ULIDs (`parse_ulid_fields`); settings checked against the register; bounded sizes (custom text 1024, barcodes per item); SQL through bound parameters only | — |
| V6 Stored cryptography | Partly | XChaCha20-Poly1305 for stored secrets, Argon2id for credentials, minisign for releases; key register (A8) | Release signing outside CI (A1); key rotation drills |
| V7 Error handling and logging | Met | AIP-193 error envelope with no stack traces; no personal data in logs or events (AGENTS.md §2); append-only, hash-chained audit trail (ADR-0069) | Log retention as configuration (B6) |
| V8 Data protection | Partly | Personal values kept apart, behind consent, read only with `data.personal.read` (ADR-0206); retention sweeps; T1/T2/T3 classification | A DPIA per country before customer analytics; erasure in backups documented ([guides/data-subject-requests.md](../guides/data-subject-requests.md)) |
| V9 Communication | Met | HTTPS to every supplier; store-LAN HTTPS with its own root (ADR-0281); HSTS on the console | — |
| V10 Malicious code | Partly | `cargo deny` advisories and licences each PR; gitleaks; pinned actions (`xtask actions-pinned`) | SBOM (B2) |
| V11 Business logic | Met | Money is integer minor units; prices, tax and totals computed by `pos-core` only (ADR-0290, ADR-0292); price overrides need a reason and an approver (ADR-0219); idempotent order intake on `(sales_channel, external_reference)` | Per-key rate limits on `/v1` — ADR-0293 (proposed) |
| V12 Files and resources | Met | Media uploads checked to be images, stored by id, audited; outbound calls refuse unsafe URLs and reserved headers (gateway), webhooks limited to allowed hosts (ADR-0287) | — |
| V13 API and web service | Partly | OpenAPI documents held to the code (ADR-0177); `429` with `Retry-After` on sign-in, `/v1/orders` and `/sync`; no CORS headers, so a key is never usable from a browser | `/v1/stores/{id}/rollups/daily` has no limit — ADR-0293; the edge answers plain-text errors (documented deviation, ADR-0137) |
| V14 Configuration | Partly | CSP, `X-Frame-Options: DENY`, `nosniff` and `Referrer-Policy` on the console; all configuration from the cloud (ADR-0004); secrets never in the repository | `main` has no branch protection (C4 A.8.32, B8); production hardening checklist per fork ([fork-checklist.md](../fork-checklist.md)) |

**Next:** the ISMS lead adopts or corrects each row, then the pentest (C10) tests the Partly rows first.
