# ADR-0284 — A store reports its free disk, and the cloud alerts before it fills

**Status** Accepted 2026-12-16 under the owner's approval of Phase 8 (2026-12-16) · **Owner** @maintainers-cloud ·
**Date** 2026-12-16 · ISO plan item B8 (Annex A 8.6, 8.32) · Extends
[ADR-0073](0073-alerting.md) and [ADR-0068](0068-fleet-liveness.md) · Relates to
[ADR-0117](0117-a-headless-store-keeps-a-log.md), [`AGENTS.md`](../../AGENTS.md) §6

## Context

ADR-0073 listed free disk as a signal that "exists nowhere". When a store server's disk fills, it
stops committing sales: SQLite refuses the write and the till shows an error while a guest waits.
Nothing warns before that happens. ISO 27001 Annex A 8.6 (capacity management) asks for that warning.

B8 also asks for a check of branch protection and `CODEOWNERS` (Annex A 8.32). `AGENTS.md` §6 says
which paths need an owner's review. Nothing compares that list with the repository's settings, and
the brief forbids any tool from changing branch protection.

## Decision

1. **The heartbeat carries `disk`.** Each heartbeat from the store server adds
   `{ "free_bytes", "total_bytes" }` for the volume that holds its database. The field is additive
   and optional: an older store sends nothing, and the cloud keeps the last reading it had. The
   store server reads the numbers with `statvfs` on Linux and macOS (`rustix`, already in the lock)
   and `GetDiskFreeSpaceExW` on Windows (`windows-sys`, already in the lock). These are two
   direct-dependency lines and add no new crate to the tree. When the read fails, the heartbeat sends
   no `disk` rather than a guess. Two numbers about a volume carry no personal data.
2. **The cloud keeps the latest reading** on the store's liveness row (migration: two nullable
   columns, additive). The Fleet screen shows the free space.
3. **A new alert kind, `store_disk_low`**, scoped to a store like `store_offline`. It fires while
   free space is below `alert_store_disk_free_percent` (default 10) of the volume *or* below
   `alert_store_disk_free_mib` (default 2048). It is a warning, and critical below half of either
   threshold. It clears itself once space is back above both. Both thresholds are `cloud.toml`
   settings. Like every alert, it reaches the console, the webhook and email.
4. **`cargo xtask codeowners` reports and never edits.**
   - Offline, it checks that `CODEOWNERS` names an owner for each path `AGENTS.md` §6 says needs
     one (`crates/pos-core/`, `crates/pos-ports/`, `crates/pos-proto/`, `.github/`), and that every
     line has an owner.
   - With `--github <owner/repo>`, it also reads the default branch's protection through `gh api`
     (read-only). It reports whether code-owner review, linear history and required status checks
     are on.
   - It prints its findings. It exits non-zero only on the offline `CODEOWNERS` findings. The GitHub
     part is a report only, because a fork's settings belong to the fork's owner.
   - It makes no write call and needs no token beyond what `gh` already holds. A fork runs it
     against its own repository.

## Consequences

- An operator learns that a store's disk is filling days before sales stop.
- The store server gains a small platform module for the disk reading. It is tested on each
  platform's CI runner where one exists, and with an injected reading elsewhere.
- Wiring the report into CI is a `.github/` change, which the owner makes. The PR proposes the step.
