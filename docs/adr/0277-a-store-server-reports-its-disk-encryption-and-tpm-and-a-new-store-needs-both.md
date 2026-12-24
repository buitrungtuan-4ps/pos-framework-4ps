# ADR-0277 — A store server reports its disk encryption and TPM, and a new store needs both

**Status** Accepted 2026-12-16 under the owner's approval of Phase 7 (2026-12-16) · **Owner** @maintainers-edge ·
**Date** 2026-12-16 · Phase 7 (ISO plan A5, decision Q2) · Relates to [ADR-0001](0001-offline-first-store-autonomy.md),
[ADR-0086](0086-edge-keyvault-and-activation.md), [ADR-0110](0110-edge-placement-is-a-deployment-axis.md),
[ADR-0151](0151-a-headless-linux-box-seals-its-secrets-with-systemd-creds.md),
[ADR-0206](0206-a-personal-custom-value-stays-on-its-store-and-expires-on-its-own-clock.md) · ADR-0280

## Context

A POS Store Server holds sales, staff and some guests' personal data. Its secrets are sealed by
TPM2/DPAPI (ADR-0086, ADR-0151), but nothing requires or reports full-disk encryption, and gate
L8 asks a person to turn it on by hand. A stolen machine is risk R06 (score 12). The owner decided
(Q2): a new store whose server lacks disk encryption or a TPM 2.0 cannot activate; an existing one
gets a red warning in the console and 90 days; selling is never blocked.

## Decision

1. **The store server reads its own posture** at start and every hour:
   - `disk_encryption`: `DISK_ENCRYPTION_ON` when the volume holding its data directory is
     BitLocker-protected (Windows: `Win32_EncryptableVolume.ProtectionStatus = 1`) or sits on a
     dm-crypt device (Linux: `/sys/block/<dev>/dm/uuid` starts `CRYPT-`, for the device or a parent);
     `DISK_ENCRYPTION_OFF` when read and absent; `DISK_ENCRYPTION_UNKNOWN` when it cannot read it.
   - `tpm`: `TPM_2_0` (Windows `Win32_Tpm` spec version 2.0; Linux
     `/sys/class/tpm/tpm0/tpm_version_major` = 2), `TPM_ABSENT`, or `TPM_UNKNOWN`.
   Reading is local, read-only and never fails the server. A placement other than `IN_STORE`
   (ADR-0110) reports `*_UNKNOWN` and is governed by its host's own posture.
2. **It reports them**, additively: two optional fields on the heartbeat body, and the same two on
   the activation and claim requests. Enums follow the naming standard (`*_UNSPECIFIED` = 0). An
   older store server that sends neither reads as unknown.
3. **A new store needs both.** The cloud refuses the **first** activation of a store (no lease ever
   issued) with `STORE_DISK_NOT_ENCRYPTED` unless the request says `DISK_ENCRYPTION_ON` and
   `TPM_2_0`; the refusal says what to turn on. A replacement machine for a store that already
   trades is not refused (decision 4 applies), so a dead machine can always be swapped in minutes
   (ADR-0003).
4. **An existing store gets a warning and a deadline, never a block.** When a store's latest
   report is not both ON and 2.0, the console shows a red notice on the store's fleet row, its hub
   and the Devices screen — the disk is not encrypted or there is no TPM 2.0, fix by a date 90 days
   after the cloud first saw it lacking. Past the date the notice stays red and the alert evaluator
   raises a daily alert; selling, syncing and updates continue. The till is never told.
5. **Enforcement is a cloud setting**: `cloud.toml` `[security] store_disk_encryption` =
   `"enforce"` (decisions 3 and 4) or `"warn"` (decision 4 only). Absent means `"warn"`, so the
   demo, the simulator and test fleets keep working; `deploy/bootstrap.sh` writes `"enforce"` into a
   new deployment's `cloud.toml` and reports the value on every run.
6. `pos-proto` gains the two enums; snapshots and the OpenAPI documents change additively.

7. **The recovery key is the deployer's (ADR-0280).** The BitLocker recovery key or LUKS
   passphrase is created on the machine when its disk is encrypted and escrowed by the deploying
   organisation (its own directory, password manager or printed sheet), never by upstream or a
   vendor. The store server reports only whether its volume is protected, never the recovery key or
   its identifier, and the cloud stores nothing that opens the disk. Rotating it is the operating
   system's own tool (`manage-bde -protectors`, `cryptsetup luksChangeKey`), run by the deployer; a
   lost recovery key on a working machine is replaced the same way, and a dead machine is replaced
   by activation (ADR-0003) with no key needed.

## Consequences

- Store hardware needs a TPM 2.0 and Windows Pro (BitLocker) or a LUKS-installed Linux, as the
  store configuration guide recommends.
- ISO evidence comes from the console: every store's posture and deadline.
- Unknown counts as lacking for the warning, so an old store server shows red until it updates.
