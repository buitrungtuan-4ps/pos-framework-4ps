# ADR-0278 — Personal fields on a store server are encrypted under a sealed key

**Status** Accepted 2026-12-16 under the owner's approval of Phase 7 (2026-12-16) · **Owner** @maintainers-edge ·
**Date** 2026-12-16 · Phase 7 (ISO plan A6) · Relates to [ADR-0076](0076-subject-request-tooling.md),
[ADR-0086](0086-edge-keyvault-and-activation.md), [ADR-0124](0124-a-store-that-can-be-restored.md),
[ADR-0151](0151-a-headless-linux-box-seals-its-secrets-with-systemd-creds.md),
[ADR-0206](0206-a-personal-custom-value-stays-on-its-store-and-expires-on-its-own-clock.md) · ADR-0280

## Context

A store server keeps the personal data it must hold — a delivery recipient, a tab's guest label,
a personal custom value — in one place: `subjects.fields`, a JSON text column in its SQLite
database (ADR-0206), masked after the retention days. Events carry only a `subject_id`. A copy of
the database file (a stolen disk without full-disk encryption, a support copy) reads those fields
in clear. Full-disk encryption covers the disk while the machine is off; the plan asks for a second
layer that also covers a copied file.

## Options considered

1. **SQLCipher for the whole database.** A new C dependency and a whole-file key change; every
   query pays for data that is not personal.
2. **Rely on full-disk encryption alone.** Does not cover a copied file.
3. **Encrypt `subjects.fields` value by value under a key the OS seals** (chosen).

## Decision

1. **One field key per store server**: 32 random bytes from the OS CSPRNG, created on first need and
   kept in the edge's key vault under a new secret name (`pii_field_key`), sealed by TPM2, DPAPI or
   systemd-creds exactly like the device key (ADR-0086, ADR-0151). It never leaves the machine in
   clear and is never logged.
2. **Each `fields` value is XChaCha20-Poly1305 ciphertext**, stored as text
   `enc:v1:k<N>:` + base64(24-byte nonce ‖ ciphertext ‖ tag), with a fresh nonce per write and
   `store_id ‖ subject_id` as associated data, so a value moved to another row fails to open.
   `chacha20poly1305` is already a dependency of `pos-edge`; no new crate.
3. **Reading** opens a value in memory only for the request that needs it (a delivery slip, a
   subject request, a till showing a tab label). Masking (ADR-0206) replaces the ciphertext with the
   masked marker, as today.
4. **Existing rows migrate without loss.** On the first start of the new release a data migration
   reads each plaintext `fields`, writes it back encrypted in batches of 500 inside transactions,
   and records progress so an interrupted run resumes; a value already starting `enc:v1:` is left
   alone. Until it finishes, readers accept both forms. The schema does not change (the column
   stays `TEXT`), so the migration is additive.
5. **Restore keeps the data readable.** A store archive (ADR-0124) also carries the field key inside
   the archive's own XChaCha20-Poly1305 envelope, so restoring onto a replacement machine re-seals
   the key there and the fields open.
6. **A lost key** (machine dead, no archive) loses only the personal fields, which are short-lived by
   design; sales and events are unaffected.

7. **The key is the deployment's, and its owner can rotate it (ADR-0280).** It is generated on
   the store server and nowhere else; no one, upstream included, holds a copy, and the key bundle
   lists it by fingerprint only. The vault keeps versions (`pii_field_key` v1, v2, …) and each
   value names the version that sealed it (`enc:v1:k<N>:`). A rotation, started by the Owner from
   the POS Console Keys screen or on the store server's command line, makes a new version, seals
   new writes under it, and re-encrypts existing values with the resumable batch of decision 4;
   the old version is deleted once no value names it. Selling is never paused.

## Consequences

- A copied store database no longer shows personal data; full-disk encryption stays the first layer.
- Opening a value costs microseconds; only a few rows are personal.
- The key register lists the field key; subject-request tooling (ADR-0076) decrypts through the
  same path.
