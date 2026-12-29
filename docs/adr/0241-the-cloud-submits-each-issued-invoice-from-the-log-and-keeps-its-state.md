# ADR-0241 — The cloud submits each issued invoice from the log, keeps its state, and warns before the limit

**Status** Accepted 2026-11-25 under the owner's instruction to complete phase 10 with the
recommended options · **Owner** @maintainers-architecture · **Date** 2026-11-25 · Phase 10
(roadmap-v4 row 10) · Builds
[ADR-0225](0225-a-vietnamese-store-issues-its-e-invoice-and-the-cloud-submits-it.md) decisions 6
and 7 · Relates to [ADR-0032](0032-webhooks.md), [ADR-0073](0073-alerting.md),
[ADR-0229](0229-the-e-invoice-issue-moment-is-a-schedule.md),
[ADR-0240](0240-the-cloud-allocates-each-issuing-points-invoice-symbol.md)

## Context

Phase 7 built the cloud's submission queue (#1350) in memory, fed by nothing. An invoice a store
issues reaches the cloud as `fiscal.invoice.issued` and stops there. ADR-0225 decision 6 asks for
`PENDING`, `SUBMITTED`, `REJECTED` and `RETRYING` per invoice, a retry that is idempotent by invoice,
and an alert before the submission deadline. A queue in memory forgets all of it on a restart.

## Options considered

1. **Submit at ingest.** Ingest would wait on the provider, and an outage of the provider would hold
   up a store's whole log. Refused.
2. **A NATS consumer of its own.** A second durable cursor on the broker, for one event type.
3. **A task that reads the event log after a stored cursor**, as webhook delivery does (ADR-0032),
   and keeps each invoice's state in a table.

## Decision

**Option 3.**

1. **Feed.** One cloud task reads the event log in pages after a cursor it stores, takes each
   `fiscal.invoice.issued`, and records it once in `einvoice_submissions` (keyed by the invoice's
   id; a redelivered event changes nothing). It keeps no buyer details: the row holds the `subject_id`
   the event holds, and nothing personal.
2. **State.** Each row holds the state (`PENDING`, `RETRYING`, `SUBMITTED`, `REJECTED`), the failed
   attempts, the next attempt, the provider's reference and the provider's reason for a refusal. The
   retry rule and its bounds are #1350's: one minute doubling to an hour; a refusal is never resubmitted
   unchanged. Each pass submits at most a bounded page of due rows (AGENTS.md §2).
3. **Provider.** Each invoice is submitted through the connection it names (ADR-0229 decision 4). Until
   the owner chooses a vendor only `einvoice.sandbox` serves, so **nothing reaches the tax authority**.
4. **Overdue alert.** A new alert kind, `einvoice_overdue` (Critical), fires per store while any of its
   invoices is not `SUBMITTED` and is within the warning window of its deadline or past it. The deadline
   is the end of the day after the invoice's date and the window is six hours; **both figures are the
   recommended reading, to be confirmed by legal or the accountant**. It clears once every such invoice
   is submitted.
5. **Reading and correcting.** `GET /admin/einvoices` lists a tenant's (and optionally one store's)
   invoices with their state, behind `console.data.read`. `POST /admin/einvoices/{invoice_id}/correct`
   records an adjustment or a replacement (ADR-0225 decision 7) behind the new permission
   `fiscal.invoice.correct` (default OWNER and ADMIN), numbered under the tenant's correction symbol
   (ADR-0240 decision 6), audited, and queued for submission like any other invoice. Which errors need
   which kind is to be confirmed by legal or the accountant.

## Consequences accepted

- One additive migration, one alert kind, one permission, two admin routes. The permission snapshot
  grows.
- A store that never comes back is still the known gap ADR-0225 names.
- The cursor is per cell. A second cloud replica would read the same pages; the row's key makes that
  harmless, at the cost of a duplicate provider call that the provider's idempotency by invoice absorbs.

## Amendment 1, 2026-11-25: the permission's id

Decision 5 names the new permission `fiscal.invoice.correct`. Console permissions are namespaced
`console.<resource>.<action>`, which a test of the catalogue enforces, so it is built as
**`console.einvoices.correct`**, with the roles decision 5 gives it (OWNER and ADMIN). Nothing else
in the decision changes.

## Amendment 2, 2026-12-28: a correction is asked under its own id

Decision 5's `POST /admin/einvoices/{invoice_id}/correct` takes an optional `correction_id`, a ULID the
caller mints once and sends with every retry. It becomes the correction's `invoice_id`, the key decision 1
records a row under. The same id with the same correction (the invoice corrected, the kind, the amount)
answers `200` with the row recorded: no second row, number or audit entry. The same id for anything else
answers `409` (`ALREADY_EXISTS` on `correction_id`). Without the field the cloud mints the id as before, and
a repeat is a second correction. Numbering is unchanged. An id lives as long as the console's form: a
correction asked again from a reopened form is a new one.

## Amendment 3, 2026-12-29: one invoice never stops the ones after it

Two invoices of a tenant should never carry one number. If a store issues one that does, decision 1's feed
keeps it as `REJECTED` under `TAKEN/<number>/<invoice id>`, which is no number, and reads on. The provider
never gets it, the overdue alert of decision 4 counts it, and neither HQ nor a void corrects it: a correction
names a number, and that number is the other invoice's. A void of an invoice refused before its vendor
numbered it is likewise left to HQ. An outcome that cannot be written makes that invoice wait under decision
2's retry rule, so the pass goes on with the next.

The list answers the number the store issued and a flag that another invoice holds it; `TAKEN/…` is never
shown as a number. The alert stays until a later record decides how such an invoice is closed.

## Amendment 4, 2026-12-29: a pass submits until nothing is due

Decision 2 submitted a bounded page a pass, one invoice after another: about 190,000 a day at 300 ms an
answer, where a large fleet issues 500,000. A pass now reads a page of 200, submits it, and reads the next
until nothing is due or five minutes are spent. `[einvoice] submissions_at_once` in `cloud.toml` (8, from 1
to 64) invoices of one connection are with the provider together, a setting because each provider limits how
fast it may be asked. Corrections go in turn, and one is due only once the invoice it corrects is no longer
waiting. The overdue alert of decision 4 counts the unsubmitted invoices by date in the database, where it
read the newest 1,000 and could miss the oldest.

Up to `submissions_at_once` invoices per connection may be asked twice after a crash or a moved lease; an
adapter must answer a repeated number as the same invoice, and its contract suite holds it to that
(`submits_the_number_the_store_issued`). Invoices of one store may reach the provider out of number order.
Whether that matters is to be confirmed with the provider and the accountant; `submissions_at_once = 1` sends
them one at a time.
