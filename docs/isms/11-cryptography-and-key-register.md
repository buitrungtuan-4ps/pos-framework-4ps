# A8 — Cryptography policy and key register

> **Bản nháp do AI soạn — chờ người phụ trách ISMS duyệt.**
> *AI-drafted — awaiting review by the ISMS lead. No key, secret or fingerprint is written here;
> holders are roles until people are named, and their names go in `MAINTAINERS.md` and the ISMS
> lead's offline copy.*

**Status** Draft · **Owner** ISMS lead (to be appointed) · **Last reviewed** 2026-12-16

ISO/IEC 27001:2022 A.8.24 (use of cryptography), A.5.17, A.8.13; [topic policy §2](02-topic-policies.md).

## 1. Policy

1. **Approved algorithms only**, the ones the repository already uses: XChaCha20-Poly1305
   (authenticated encryption at rest), Argon2id (passwords and PINs), Ed25519 via minisign (release
   signatures), HMAC-SHA-256 (tokens and webhook signatures), TLS 1.2 or 1.3 with the platform's
   default suites (in transit), ECDSA P-256 for private certificates. Anything else needs an ADR.
2. **No home-made cryptography**: constructions come from audited crates already in the workspace;
   a new crypto dependency needs an ADR (AGENTS.md §7).
3. **Keys are generated where they are used** (the host, the store server, the holder's offline
   machine) from the operating system's CSPRNG, and are never sent back to the repository or CI
   (SECURITY.md boundaries 1–2).
4. **Every key below has an owner, a rotation period and a loss procedure.** A key not in this
   register is an incident.
5. **Rotation never breaks a store**: a new key is introduced beside the old one, and the old one is
   retired only once nothing depends on it.

## 2. Key register

| # | Key | Protects | Where it lives | Holder (role) | Rotation | If lost or exposed |
|---|---|---|---|---|---|---|
| K1 | Release signing key A (minisign) | Every store's updates | Holder A's offline machine or hardware key | Release key holder A | Yearly (first half) | the release-signing record, decision 5 (pending owner review); key B signs meanwhile; incident |
| K2 | Release signing key B (minisign) | Same | Holder B's offline machine or hardware key | Release key holder B | Yearly (second half) | Same, key A signs |
| K3 | CI release signing secret `MINISIGN_SECRET_KEY` | Same, until the release-signing record's workflow change lands | GitHub Actions secret (`production` Environment) | Repository owner | Retire after the workflow change (release-signing record, decision 6) | Remove its public half from `POS_EDGE_TRUSTED_KEYS`; incident |
| K4 | Windows Authenticode certificate (if bought) | Windows trust of the installer | Hardware token | A release key holder | At certificate expiry | Revoke with the CA (ADR-0142) |
| K5 | Cloud environment key (systemd-creds, versioned) | Wraps the per-tenant vendor-secret keys | `/etc/credstore.encrypted`, TPM2-sealed where present | Technology lead | Yearly, `cloud-keys.sh new` + `keys rotate --environment` | Rotate; re-wrap; vendor secrets re-entered if unreadable |
| K6 | Per-tenant integration keys (XChaCha20-Poly1305) | Vendor credentials (e-invoice, delivery, ERP) | PostgreSQL, wrapped by K5 | Technology lead | Rotatable per tenant (`keys rotate`) | Rotate; ask the vendor to rotate the credential |
| K7 | `archive_key_secret` | Derives each store's archive key (store backups) | `secrets/cloud.toml` on the host | Technology lead | Only with a re-archive plan: old archives need the old secret | Keep the old one offline to read old archives; incident |
| K8 | `table_token_secret` | QR table tokens | `secrets/cloud.toml` | Technology lead | Yearly, or on exposure (reprints QR codes) | Rotate; reprint table codes |
| K9 | `internal_shared_secret` | `/internal` routes (ADR-0097) | `secrets/cloud.toml` | Technology lead | Yearly | Rotate and restart |
| K10 | NATS token | The event bus | `secrets/nats.conf`, each store's `env` | Technology lead | With per-store mTLS (ADR-0089) | Rotate fleet-wide in a maintenance window |
| K11 | PostgreSQL password, Garage access keys, Garage `rpc_secret` | Cloud data services | `secrets/` on the host | Technology lead | Yearly | Rotate; restart the service |
| K12 | Cloud TLS certificate (ACME or bring-your-own) | HTTPS and NATS client port | `secrets/tls/` | Technology lead | Automatic (ACME) or at expiry | Reissue; ACME revokes |
| K13 | Private NATS CA and server certificate (cloud-encryption record, once built) | Bus TLS without a public certificate | `secrets/nats-ca/` | Technology lead | CA 10 years; server certificate yearly | Reissue; restart nats and pos_cloud |
| K14 | Backup crypt key (rclone crypt password and salt, cloud-encryption record) | Off-site cloud backups | Host rclone config **and** an offline copy | Technology lead + ISMS lead | Every 2 years with a full new backup | Without the offline copy the backups are lost: keep two |
| K15 | Cell directory signing key | Which cell a tenant lives in (ADR-0179) | Offline, with the release keys | Release key holders | Yearly | Re-sign and redistribute the directory |
| K16 | Store server device key and vault key | The store's credential and sealed secrets | OS keyring service `pizza4ps-pos-edge` / DPAPI / systemd-creds (TPM2) on each store | Store server (machine) | With machine replacement | Revoke the device; new activation code |
| K17 | Store sync API keys | `/sync` for hand-set-up stores | `/etc/pos-edge/env` mode 0600 / service registry | Technology lead | On staff change or yearly | Revoke in the console; issue a new one |
| K18 | Console TOTP secrets, Argon2id password hashes | Console sign-in | PostgreSQL | Each admin | On device loss | Reset through break-glass (two people, H4) |
| K19 | Till staff PIN hashes (Argon2id) | Till sign-in | Store database, pushed from the cloud | Each person | On request or leaving | Reset PIN in the console |
| K20 | Webhook signing secrets | Outbound webhook authenticity | PostgreSQL per endpoint | Tenant admin | On exposure | Rotate the endpoint secret |
| K21 | Store LAN certificates (A7, once built) | HTTPS between tills and the store server | Each store server | Store server (machine) | Issued at activation, renewed before expiry | Reissue; tills re-trust at pairing |
| K22 | Personal-field key (A6, once built) | Personal fields in the store database | Sealed by TPM2/DPAPI on each store | Store server (machine) | With machine replacement | Data re-encrypted under a new key at migration |

## 3. Rotation calendar

| Month | Rotate |
|---|---|
| January | K1 (key A) |
| March | K5, K9, K11 |
| June | K8 (with planned QR reprint), K15 |
| July | K1 → K2 (key B) |
| Any time | K3 retired once the release workflow stops signing |

The ISMS lead records each rotation (date, key, who) in the offline register copy; the record is
reviewed at the management review (C9).
