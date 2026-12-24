# A8 — Cryptography policy and key register

> **Bản nháp do AI soạn — chờ người phụ trách ISMS duyệt.**
> *AI-drafted — awaiting review by the ISMS lead. No key, secret or fingerprint is written here;
> holders are roles in the deploying organisation until people are named, and their names go in `MAINTAINERS.md` and the ISMS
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
3. **Every key belongs to the deployment that generated it** (the deployer-owned-keys record,
   ADR-0280): it is generated where it is used (the deployer's host, the store server, the deployer's
   holder's offline machine) from the operating system's CSPRNG, and is never sent back to the
   repository, CI, upstream or a vendor (SECURITY.md boundaries 1–2). No key, default secret or
   trust anchor is shipped in the source. Whoever deploys (the repository owner, or anyone who forks
   and deploys) receives the recovery-class keys in one encrypted key bundle with a one-time
   recovery passphrase, and rotates every key themselves with the command in the table.
4. **Every key below has an owner, a rotation period and a loss procedure.** A key not in this
   register is an incident.
5. **Rotation never breaks a store**: a new key is introduced beside the old one, and the old one is
   retired only once nothing depends on it.

## 2. Key register

| # | Key | Protects | Generated where | Where it lives | Holder (role) | Handed over | Rotation | Rotation command | If lost or exposed |
|---|---|---|---|---|---|---|---|---|---|
| K1 | Release signing key A (minisign) | Every store's updates | Holder A's offline machine (`minisign -G`; `cargo xtask release-key new` once built) | Holder A's offline machine or hardware key | Release key holder A | Holder keeps it; public half goes into the deployer's build | Yearly (first half) | Overlap release (release-signing record, decision 5) | the release-signing record, decision 5 (pending owner review); key B signs meanwhile; incident |
| K2 | Release signing key B (minisign) | Same | Holder B's offline machine, as K1 | Holder B's offline machine or hardware key | Release key holder B | As K1 | Yearly (second half) | As K1 | Same, key A signs |
| K3 | CI release signing secret `MINISIGN_SECRET_KEY` | Same, until the release-signing record's workflow change lands | Upstream's repository secret (legacy; not deployer-owned) | GitHub Actions secret (`production` Environment) | Repository owner | Not handed over: retired | Retire after the workflow change (release-signing record, decision 6) | Retire (release-signing record, decision 6) | Remove its public half from `POS_EDGE_TRUSTED_KEYS`; incident |
| K4 | Windows Authenticode certificate (if bought) | Windows trust of the installer | The certificate authority, to the deployer's hardware token | Hardware token | A release key holder | Token kept by a key holder | At certificate expiry | Renew with the CA | Revoke with the CA (ADR-0142) |
| K5 | Cloud environment key (systemd-creds, versioned) | Wraps the per-tenant vendor-secret keys | Cloud host, `deploy/cloud-keys.sh new` | `/etc/credstore.encrypted`, TPM2-sealed where present | Technology lead | Key bundle | Yearly, `cloud-keys.sh new` + `keys rotate --environment` | `cloud-keys.sh new` + `pos-cloud keys rotate --environment` | Rotate; re-wrap; vendor secrets re-entered if unreadable |
| K6 | Per-tenant integration keys (XChaCha20-Poly1305) | Vendor credentials (e-invoice, delivery, ERP) | Cloud, on first secret per tenant | PostgreSQL, wrapped by K5 | Technology lead | Not handed over (wrapped by K5) | Rotatable per tenant (`keys rotate`) | `pos-cloud keys rotate --tenant <tenant_id>` | Rotate; ask the vendor to rotate the credential |
| K7 | `archive_key_secret` | Derives each store's archive key (store backups) | `deploy/bootstrap.sh` on the host | `secrets/cloud.toml` on the host | Technology lead | Key bundle | Only with a re-archive plan: old archives need the old secret | `pos-cloud keys rotate archive` (versioned; once built) | Keep the old one offline to read old archives; incident |
| K8 | `table_token_secret` | QR table tokens | `deploy/bootstrap.sh` | `secrets/cloud.toml` | Technology lead | Key bundle | Yearly, or on exposure (reprints QR codes) | `pos-cloud keys rotate table-token` (previous accepted 30 days; once built) | Rotate; reprint table codes |
| K9 | `internal_shared_secret` | `/internal` routes (ADR-0097) | `deploy/bootstrap.sh` | `secrets/cloud.toml` | Technology lead | Key bundle | Yearly | `pos-cloud keys rotate internal` (once built) | Rotate and restart |
| K10 | NATS token | The event bus | `deploy/bootstrap.sh` | `secrets/nats.conf`, each store's `env` | Technology lead | Key bundle | With per-store mTLS (ADR-0089) | `pos-cloud keys rotate nats-token` (once built) | Rotate fleet-wide in a maintenance window |
| K11 | PostgreSQL password, Garage access keys, Garage `rpc_secret` | Cloud data services | `deploy/bootstrap.sh` | `secrets/` on the host | Technology lead | Key bundle | Yearly | `pos-cloud keys rotate postgres\|garage` (once built) | Rotate; restart the service |
| K12 | Cloud TLS certificate (ACME or bring-your-own) | HTTPS and NATS client port | Caddy on the host (ACME) or the deployer's CA | `secrets/tls/` | Technology lead | Not needed: reissued | Automatic (ACME) or at expiry | Automatic, or replace the files | Reissue; ACME revokes |
| K13 | Private NATS CA and server certificate (cloud-encryption record, once built) | Bus TLS without a public certificate | `deploy/bootstrap.sh` (`openssl`) | `secrets/nats-ca/` | Technology lead | Key bundle (CA key) | CA 10 years; server certificate yearly | Bootstrap reissues; CA cross-trusted then retired | Reissue; restart nats and pos_cloud |
| K14 | Backup crypt key (rclone crypt password and salt, cloud-encryption record) | Off-site cloud backups | `deploy/bootstrap.sh`, generated, never typed | Host rclone config **and** an offline copy | Technology lead + ISMS lead | Key bundle **and** recovery sheet | Every 2 years with a full new backup | New crypt remote + full backup | Without the offline copy the backups are lost: keep two |
| K15 | Cell directory signing key | Which cell a tenant lives in (ADR-0179) | The deployer's offline machine (minisign) | Offline, on the deployer's machine | The deployer's directory key holder (owner or delegate, never the release key) | Holder keeps it; public half in `[cell] directory_public_key` | Yearly | New key in `[cell]`, re-sign the directory | Re-sign and redistribute the directory |
| K16 | Store server device key and vault key | The store's credential and sealed secrets | The store server at activation | OS keyring service `pizza4ps-pos-edge` / DPAPI / systemd-creds (TPM2) on each store | Store server (machine) | Fingerprint only | With machine replacement | Re-activation with a new code | Revoke the device; new activation code |
| K17 | Store sync API keys and integrator (partner) API keys | `/sync` for hand-set-up stores; `/v1` for a named partner (ADR-0287) | POS Cloud, on request in the console | `/etc/pos-edge/env` mode 0600 / service registry; the partner's own secret store | Technology lead | Shown once to the requester | On staff change, partner change, or yearly | **Rotate** in the console: the replacement is shown once and the old key lives for an overlap of 0–168 hours (default 24), then stops | Revoke in the console; issue a new one |
| K18 | Console TOTP secrets, Argon2id password hashes | Console sign-in | POS Cloud at enrolment | PostgreSQL | Each admin | Shown once (TOTP) to the person | On device loss | Re-enrol | Reset through break-glass (two people, H4) |
| K19 | Till staff PIN hashes (Argon2id) | Till sign-in | Chosen by the person; hashed by POS Cloud | Store database, pushed from the cloud | Each person | Not handed over | On request or leaving | Reset in the console | Reset PIN in the console |
| K20 | Webhook signing secrets | Outbound webhook authenticity | POS Cloud at endpoint registration | PostgreSQL per endpoint | Tenant admin | Shown once to the tenant admin | On exposure | Register a new secret, retire the old | Rotate the endpoint secret |
| K21 | Store-LAN root CA and store intermediates (ADR-0281) | HTTPS between devices and the store server | POS Cloud's store-LAN CA, per deployment, on first need (ECDSA P-256; root 10 years, intermediate 1 year); each store server makes its own key and sends only the public key | Root: PostgreSQL `store_lan_roots`, its private key sealed under the environment key (ADR-0217). Intermediate keys: each store server | Deployer's Owner (root); store server (machine) | Key bundle: `pos-cloud keys bundle --store-lan-root` (root certificate and key); store keys stay on the store | Root on need; intermediate renewed over `/sync` when 60 days remain | Root rotation from the Keys screen (ADR-0281 decision 7, not built yet); an intermediate by re-activation | Root from the bundle; a store server re-activated gets a new intermediate, and devices that trust the root keep working |
| K22 | Personal-field key (A6, once built) | Personal fields in the store database | The store server | Sealed by TPM2/DPAPI on each store | Store server (machine) | Fingerprint only | With machine replacement | Console Keys screen or store command line: new version, values re-encrypted | Data re-encrypted under a new key at migration |
| K23 | `integration_secret` | Vendor connection secret fields (ADR-0153) | `deploy/bootstrap.sh` | `secrets/cloud.toml` | Deployer's technology lead | Key bundle | With K5 | `pos-cloud keys rotate integration` re-seals every connection (once built) | From the bundle; else re-enter the vendor credentials |
| K24 | Console SSO client secret (SSO record, once built) | Console sign-in through the identity provider | The deployer's own identity provider | PostgreSQL, sealed (ADR-0217) | Deployer's Owner | Not handed over (the provider holds the source) | Yearly | Paste a second secret on the Keys screen, then delete the old at the provider | Break-glass sign-in; paste a new one |
| K25 | Disk recovery keys (LUKS / BitLocker) | Cloud host and store server disks | Each machine when its disk is encrypted | The deploying organisation's escrow | Deployer's technology lead | Escrowed by the deployer; never reported by the store | On staff change | `cryptsetup luksChangeKey` / `manage-bde -protectors` | The operating system's recovery; a dead store machine is replaced by activation |
| K26 | Admin setup token | First super-admin enrolment (ADR-0045) | `deploy/bootstrap.sh` | `secrets/cloud.toml` until used | Deployer | Read from the host once | Single use | Removed after enrolment; `deploy/reset-admin.sh` mints a new one | Mint a new one |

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
