# ADR-0275 — Releases are signed offline by two named key holders

**Status** Accepted 2026-12-16 under the owner's approval of Phase 7 (2026-12-16) · **Owner** @maintainers-security ·
**Date** 2026-12-16 · Phase 7 (ISO plan A1, decision Q1) · Relates to [ADR-0047](0047-minisign-verification.md),
[ADR-0092](0092-artifact-trust-chain.md), [ADR-0142](0142-windows-signing-is-the-forks-choice.md),
[ADR-0274](0274-pos-is-a-community-framework-product-names-and-no-brand.md),
ADR-0280

## Context

Three documents disagree about where the update signing key lives. `SECURITY.md` boundary 1 and
`docs/engineering-guide.md` §6 say the key never touches CI: CI builds, a maintainer signs offline.
`.github/workflows/release.yml` and `docs/release-runbook.md` sign on the runner with
`MINISIGN_SECRET_KEY`, a GitHub Actions secret on the `production` Environment. `MAINTAINERS.md`
asks for two people able to sign and names none (gate-register H17). An ISO/IEC 27001 auditor asks
about this first (A.8.24, A.8.32), and a key that signs every store's update is the single
highest-impact secret in the system (risk R01). On 2026-12-16 the owner chose signing outside CI,
two named holders and yearly rotation (Q1).

## Options considered

1. **Keep signing in CI behind the Environment's reviewer.** One reviewer click releases a key that
   any compromised workflow step can read; the documents stay contradictory.
2. **Sign in CI with a cloud KMS key.** Adds an infrastructure dependency and a cloud account that
   can sign; still online.
3. **CI builds; a named holder signs offline** (an air-gapped machine or a hardware key) (chosen).

## Decision

1. **Two keys, two holders, named by the deploying organisation.** Every deployment that builds
   its own releases names its own two holders and generates its own two keys (ADR-0280 rule 4); no
   key is shared with, or held by, anyone outside that organisation. For upstream's releases key A
   is held by `[KEY HOLDER A]` and key B by `[KEY HOLDER B]` (names chosen by the owner and recorded
   in `MAINTAINERS.md` and the key register, A8): upstream's instance of the rule. Each is a minisign
   Ed25519 key generated on the holder's offline machine or hardware key; the secret half never
   exists on a networked machine, a runner, a VPS or a store. Both public keys are baked into every
   `pos-edge` through `POS_EDGE_TRUSTED_KEYS` (comma-separated, ADR-0047/ADR-0092), so either holder
   can sign a release alone and the loss of one key never stops releases. The trust anchor is a
   build input of the deployment that builds, never a constant in the code and never cloud
   configuration (ADR-0092).
2. **CI builds, it does not sign.** The release workflow builds every artifact, writes their SHA-256
   sums and the SBOM (ISO plan B2), and publishes a **draft** release with no `.minisig`. A draft is
   never offered to stores: the cloud's fetch reads a published release by its tag
   (`crates/pos-cloud/src/release_source.rs`, ADR-0088), which does not return a draft, and wants each
   artifact's `.minisig` beside it; the edge refuses an unsigned artifact (ADR-0047).
3. **A holder signs offline.** The holder carries the artifacts and the sums file to the offline
   machine (removable media), checks every SHA-256 against the sums the CI run printed, signs each
   artifact with `minisign -S`, and carries back only the `.minisig` files. They are attached to the
   draft, and the release is published by a maintainer other than the signer when one is available.
4. **CI checks before publishing.** A verification job (in a non-release workflow, run on the draft)
   verifies every `.minisig` against `POS_EDGE_TRUSTED_KEYS` and fails if any artifact is unsigned
   or signed by an unknown key. It holds no secret.
5. **Yearly rotation, one key at a time.** Each key is rotated once a year, A in the first half, B
   in the second: the new public key joins `POS_EDGE_TRUSTED_KEYS` in one release; the new key signs
   from the next release; the old public key leaves once no release it signed is still in a rollout
   ring. A lost or exposed key is rotated at once the same way, and the event is an incident (C6).
6. **The workflow change is the owner's.** Agents never edit release workflows or signing secrets
   (AGENTS.md §8). This record proposes the change to `.github/workflows/release.yml`:
   - remove both "Fail early if the signing key is absent or malformed" steps and the minisign
     signing step, and the `MINISIGN_SECRET_KEY` / `MINISIGN_PASSWORD` secrets they read;
   - publish the GitHub Release as a draft (`draft: true`) with the artifacts, `SHA256SUMS` and the
     SBOM;
   - keep the `POS_EDGE_TRUSTED_KEYS` preflight, which now must list two keys;
   - after the change, delete the `MINISIGN_SECRET_KEY` secret from the repository and the
     Environment, and retire the key it held (remove its public half from `POS_EDGE_TRUSTED_KEYS`
     once no release it signed is in a rollout).

   Until the owner applies it, CI still signs with the secret: that is a known exception, recorded
   as risk R01 in `docs/isms/03-risk-register.md` and in `SECURITY.md`.
7. **A fork signs its own releases.** A fork that publishes builds sets `POS_EDGE_TRUSTED_KEYS` to
   its own two public keys in its own repository and follows decisions 2–5 with its own holders;
   it needs nothing from upstream. A deployment that installs upstream's published builds trusts
   upstream's two holders by that choice, and can switch to its own keys by building once.
8. **Windows Authenticode** stays the fork's choice (ADR-0142) and follows the same rule where a
   certificate exists: its private key is on a hardware token held by a key holder, not in CI.

## Consequences

- A release needs a person with an offline key; releases are no longer push-button. The two-holder
  rule keeps that from becoming a single point of failure.
- The runbook gains the offline signing procedure; the CI-signing procedure stays documented until
  the workflow changes, then it is removed.
- The key register (A8) records both keys, their holders, rotation dates and the loss procedure.
