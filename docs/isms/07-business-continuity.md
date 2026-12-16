# C7 — Business continuity plan (ICT readiness)

> **Bản nháp do AI soạn — chờ người phụ trách ISMS duyệt.**
> *AI-drafted — awaiting review by the ISMS lead. The recovery objectives need top management's
> approval.*

**Status** Draft · **Owner** ISMS lead (to be appointed) · **Last reviewed** 2026-12-16

ISO/IEC 27001:2022 A.5.29, A.5.30, A.8.13, A.8.14. Built on `docs/capacity-and-reliability.md` §5.

## 1. The property the plan rests on

No failure stops a store from selling except that store's own hardware, and that is a 5–10 minute
swap (ADR-0001, ADR-0003). A POS Cloud outage costs administration, reporting and QR ordering, not
takings.

## 2. Recovery objectives (proposed)

| Service | RTO (back in service) | RPO (data loss at most) | How |
|---|---|---|---|
| Selling at a store | 10 minutes after a replacement machine arrives | Seconds (SQLite WAL); synced events are already safe | Activation code on a spare machine |
| POS Cloud (console, reports, sync, QR) | 60 minutes | Minutes, with continuous WAL archiving | Restore from the encrypted backup to a fresh host |
| POS Cloud from the stores, if every backup is lost | 1 working day | Nothing a store still retains (90 days by default, ADR-0145) | Stores replay their synced events (the replay command is not built yet) |
| Release pipeline | 2 working days | None | Rebuild from the repository; sign with the second key holder's key |

## 3. Scenarios

| Scenario | Response | Owner |
|---|---|---|
| Store server dies | Spare machine + new activation code; old one revoked | Store operations |
| Store network down | Keep selling; QR ordering pauses; marketplaces show busy | Store operations |
| POS Cloud host lost | Restore from the off-site encrypted backup (A3) to a new host in the same country; repoint DNS | Technology lead |
| PostgreSQL corrupt | Restore the last good backup; then reconcile from the stores | Technology lead |
| Bad release | Canary self-test and automatic rollback; kill switch for the ring | Maintainers |
| Cloud provider unavailable in a region | Restore in another provider in the same country from the off-site copy (Q6) | Technology lead |
| E-invoice provider down | Issue offline against pre-allocated numbers; submit when it returns | Store operations |
| A release key holder unavailable | The second holder signs (A1); a new second holder is named within 30 days | Top management |
| Key person leaves | Accounts revoked (C8); documented runbooks let another person operate | ISMS lead |

## 4. Tests

- **Nightly:** restore drill of the encrypted cloud backup (`deploy/restore-drill.sh`) and of a store
  archive (`deploy/store-restore-drill.sh`); a failure is an incident (C6).
- **Every quarter:** a store-server swap at a test store, timed.
- **Every year:** a full POS Cloud restore to a fresh host in the off-site provider, timed against
  the RTO; result recorded and reviewed at the management review (C9).
