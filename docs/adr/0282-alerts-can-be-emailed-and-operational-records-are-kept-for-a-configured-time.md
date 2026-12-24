# ADR-0282 — Alerts can be emailed, and operational records are kept for a configured time

**Status** Accepted 2026-12-16 under the owner's approval of Phase 8 (2026-12-16) · **Owner** @maintainers-cloud ·
**Date** 2026-12-16 · ISO plan item B6 (Annex A 8.15, 8.16) · Extends
[ADR-0073](0073-alerting.md) · Relates to [ADR-0035](0035-retention-and-pii-masking.md),
[ADR-0069](0069-audit-trail.md), [ADR-0117](0117-a-headless-store-keeps-a-log.md),
[ADR-0274](0274-pos-is-a-community-framework-product-names-and-no-brand.md), and the
deployer-owned keys ADR (ADR-0280)

## Context

ADR-0073 delivers an alert to the console and, when configured, to one signed webhook. It named
email as a later channel. Many deployments have no service that receives a webhook, so an alert at
02:00 waits until somebody opens the console. ISO 27001 Annex A 8.16 asks that monitoring reach a
person.

Annex A 8.15 asks for a defined retention of operational logs. Today none is configured:

- container logs are capped by size in `deploy/compose.yml` (10 MB × 3 per container), a constant;
- resolved rows in `alerts` are kept forever, though migration 0027 says "kept until retention";
- expired rows in `admin_sessions` are kept forever, with the IP address and user agent of each
  console sign-in;
- the store server's log is already bounded: one run's file and the previous one (ADR-0117).

The owner decided on 2026-12-16 that every key and secret belongs to the deployment that generated
it (ADR-0280). An email channel needs SMTP credentials, so that rule applies here.

## Options considered

1. **An email API vendor (HTTP).** One more vendor account the deployment depends on, and a
   different API per vendor. Rejected by the owner's rule against depending on anyone.
2. **A mail crate (`lettre`).** A new dependency tree for one plain-text message.
3. **SMTP submission over the TLS stack `pos-cloud` already has** (chosen). `tokio-rustls` and
   `webpki-roots` are already dependencies; SMTP submission of one plain-text message is a short,
   testable exchange. No new dependency.

## Decision

1. **An email channel beside the webhook.** `[alert_email]` in `cloud.toml` arms it:
   `smtp_host`, `smtp_port` (default 465), `tls` (`implicit`, the default, or `starttls`),
   `username` and `password` (both or neither), `from`, and `to` (1 to 10 addresses). Both
   channels may be armed; each receives every newly-opened batch, as the webhook does today
   (ADR-0073 slice 4). A batch is one message, so twelve stores dropping off at once is one email.
2. **TLS always, certificates verified.** There is no plain SMTP mode. The server certificate is
   verified against the same roots the webhook sender uses. Credentials are sent only after TLS
   is up (`AUTH PLAIN`). The SMTP host is set by the deployer in a secrets file, not by a tenant,
   so it may be a private relay; it is not put through the webhook SSRF vet.
3. **The body carries what the webhook body carries and nothing more:** kind, severity, tenant id,
   dedup key, the composed one-line summary and the numeric detail. No personal data, by the
   same guard (`the_delivered_body_carries_no_free_text_beyond_the_composed_summary`). The
   subject line is a count and the kinds.
4. **The SMTP credentials are deployer-owned.** They live only in the deployment's `cloud.toml`
   under `deploy/secrets/` (git-ignored), which the deployer writes. The source carries no
   default host, account or password. The password is never logged, never shown in the console
   and never sent anywhere but the deployer's own SMTP server. Rotation: change the password at
   the mail provider, put the new one in `cloud.toml`, restart `pos-cloud`. Stores keep selling
   during the restart.
5. **A delivery failure is not a failed pass** (ADR-0073): one attempt per batch with a bounded
   timeout, the reason in the evaluator's health detail and the log, no retry loop.
6. **Operational records are kept for `operational_retention_days`** (in `cloud.toml`, default 90,
   from 7 to 3650). A daily sweep deletes alerts resolved earlier than that and console sessions
   that expired earlier than that. Open alerts and live sessions are never touched.
7. **Container log size is configuration.** `LOG_MAX_SIZE` (default `10m`) and `LOG_MAX_FILES`
   (default `3`) in the deployment's `.env` set the `json-file` limits in `deploy/compose.yml`.
   The defaults are today's constants.
8. **Out of scope.** `audit_log` is evidence, not an operational log: it stays append-only
   (ADR-0069) and its retention is the ISMS owner's decision. Personal-record retention stays
   `retention_days` (ADR-0035). The store server's log stays as ADR-0117 bounds it.

## Consequences

- An alert reaches a person by email with no vendor account and no new dependency.
- A small SMTP client lives in `pos-cloud`, with tests against a scripted server. It does no MIME
  beyond one plain-text UTF-8 part.
- Resolved alerts older than 90 days disappear from the console's alert history by default. A
  deployment that wants them longer raises the setting.
- `docs/deploy-runbook.md` gains the `[alert_email]` section, the rotation steps and the retention
  settings; `docs/isms/` records the retention values.
