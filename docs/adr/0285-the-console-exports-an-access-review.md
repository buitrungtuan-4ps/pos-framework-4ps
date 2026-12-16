# ADR-0285 — The console exports an access review

**Status** Accepted 2026-12-16 under the owner's approval of Phase 8 (2026-12-16) · **Owner** @maintainers-cloud ·
**Date** 2026-12-16 · ISO plan item B5 (Annex A 5.18) · Extends
[ADR-0067](0067-multi-admin-console-rbac.md) and [ADR-0069](0069-audit-trail.md) · Relates to
[ADR-0119](0119-each-admin-signs-in-as-themselves.md), [ADR-0117](0117-a-headless-store-keeps-a-log.md)
decision 6

## Context

ISO 27001 Annex A 5.18 asks that access rights are reviewed at planned intervals. A reviewer needs a
list of who holds which permission and whether each account is still used, as a file to sign and
keep. The Admins screen shows the roster and each admin's role, but not what the role grants, not
when the admin last signed in or changed anything, and it cannot be exported.

The facts already exist:

- `role_grants` derives each role's permissions from the fixed catalogue (ADR-0067);
- `admin_users.last_used_totp_step` is the newest TOTP step an admin signed in with, so it gives
  the time of their last password-and-TOTP sign-in (ADR-0119);
- `audit_log` records every console change with the acting admin (ADR-0069).

## Options considered

1. **Record each permission's last use per admin.** Precise "last used" per permission. It creates
   a new record of what each person did and when, outside the audit trail: an activity-monitoring
   surface that needs its own lawful basis (the reason ADR-0117 decision 6 keeps sign-in history
   off the store's disk). Rejected.
2. **Derive everything from records that already exist** (chosen). "Last used" is per admin: the
   last sign-in and the last recorded change.

## Decision

1. **`GET /admin/access-review`**, under `console.admins.invite` (Owner and Admin, the permission
   that already reads the roster). **No permission is added.** The JSON answer has:
   - one entry per admin: `admin_id`, `name`, `email`, `role`, `status`, `permissions` (the role's
     grants, as permission ids), `last_sign_in_time` (from the TOTP step; absent if never),
     `last_change_time` (newest audit entry by that admin; absent if none), `created_time`;
   - one entry per pending invitation: `email`, `role`, `invited_time`, `expires_time`;
   - `generated_time`, and the catalogue of permission ids with their descriptions.
2. **`?format=csv`** answers the same as `text/csv` with a dated file name: one row per admin and
   per invitation, a column per permission marked `x`, and a header row. A cell that begins with
   `=`, `+`, `-` or `@` is prefixed with `'`, so a spreadsheet never runs it as a formula.
3. **Each export is audited** as `access_review.export`. The report holds console admins' names and
   emails, which are personal data (ADR-0070's employee rules apply): they are never logged, and
   the file is the reviewer's to keep under the ISMS's records rule, which the console says.
4. **The Admins screen** shows each admin's last sign-in and has an "Export access review" button.
   Its strings come in en, vi and ja.
5. **Limits stated in the report.** A sign-in through SSO (ADR-0279, when built) or a recovery code
   does not move the TOTP step; SSO records its own last sign-in as a later additive field. Store
   staff permissions are reviewed per store on the People screen; their export is a follow-up.

## Consequences

- An access review is one click and a file, with no new record of anyone's activity.
- "Last used" is per admin, not per permission. A reviewer who needs to know whether a specific
  permission was exercised reads the audit trail for that admin.
- The answer's field set is published and additive from here on.
