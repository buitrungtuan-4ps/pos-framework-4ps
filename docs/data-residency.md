# Data residency: where the data rests, and when it crosses a border

**Status** Accepted · **Owner** @maintainers-architecture · **Last reviewed** 2026-11-24

> **This is not legal advice.** This page describes what the code does: where each class of data
> rests and when it leaves the country of the store it belongs to. Whether a given flow is a
> cross-border transfer in law, and what that law then requires (consent, an assessment, a filing, a
> contract, local storage), is for the operator's own legal counsel to decide, per country. **Whoever
> deploys this framework is responsible for complying with the law where they operate**: Vietnam's
> PDPD (Decree 13/2023/NĐ-CP), Japan's APPI, India's DPDP Act 2023, the GDPR and any other that
> applies. The framework gives mechanisms; it never decides a policy
> ([ADR-0114](adr/0114-region-is-required-recorded-visible.md)).

## The model in one paragraph

A **cell** is one complete cloud deployment ([`architecture.md`](architecture.md) §7,
[ADR-0179](adr/0179-cells-the-directory-and-the-front-door.md)). A store sells from its own machine
and needs no cloud to take money, so a cell's location changes where data rests, not how fast a till
works. One cell may serve stores in several countries: the cloud builds every country module by
default, and each store runs its own country's rules. A store whose country differs from its cell's
home country is **warned about and never refused**; a person with `console.stores.manage` answers
the warning with a reason, recorded in the audit trail. Running one cell per country, so that
personal data stays in its country, is an operator's choice the framework supports; it is not
enforced.

## What the data is, where it rests, and when it crosses a border

Drawn from the code as of the date above. "Crosses" means the data leaves the store's country under
the configuration described.

| Data | Personal? | Where it rests | Crosses a border when |
|---|---|---|---|
| Sales events (outbox, event log) | Pseudonymous. A name in an event payload is a compile error (`crates/pos-proto/src/pii.rs`), but events carry ids that the tenant can link to a person: `employee_id`, the member of staff who did it, and `subject_id`, a guest. Whether that is personal data, and on what basis it is kept, is to be confirmed by legal | Store SQLite, then the cell's PostgreSQL and NATS | The cell runs outside the store's country |
| Buyer record for a B2B invoice (name, tax code, address) | Yes | The store's `subjects` table only; never published to the cloud ([ADR-0107](adr/0107-the-buyer-is-a-subject.md)) | Only inside a sealed store archive (below) |
| Custom data values ([ADR-0194](adr/0194-custom-data-is-declared-and-personal-fields-are-kept-apart.md)) | No: only non-personal typed values (numbers, yes or no, list entries, dates, quantities) and the `subject_id` of an object's personal record; free text and every personal value stay on the store ([ADR-0206](adr/0206-a-personal-custom-value-stays-on-its-store-and-expires-on-its-own-clock.md) decision 3) | The store's event log, then the cell's `custom_values` table; the cell's `custom_subjects` table holds only which store holds which `subject_id`, and which store was asked to erase one, with its answer ([ADR-0359](adr/0359-an-erasure-may-name-its-store-and-the-store-says-what-it-did.md)) | The cell runs outside the store's country |
| Cloud subject records (marketplace or delivery contact) | Yes | The cell's `subjects` table, with the masking sweep and the request tool ([ADR-0076](adr/0076-subject-request-tooling.md)). A delivery order's recipient is one: kept for the store that makes the order and read only by it, until the store's retention ends ([below](#a-delivery-orders-recipient-dpia-note)) | The cell runs outside the store's country |
| Personal custom values entered at a till | Yes | The store's `subjects` table only, expiring on each field's own period. The request tool reaches them by id: an erasure travels to the store on its `erasures` config node, and the store confirms with `data.subject.masked`, which carries only the id and the time ([ADR-0206](adr/0206-a-personal-custom-value-stays-on-its-store-and-expires-on-its-own-clock.md) decision 4) | Only inside a sealed store archive |
| A delivery recipient typed at the till ([ADR-0265](adr/0265-a-delivery-recipient-typed-at-the-till-stays-on-the-store.md)) | Yes: a name, a phone and an address | The store's `subjects` table only, under the delivery order's id, where the store has turned `counter.delivery_recipient` on ([below](#a-delivery-recipient-typed-at-the-till-dpia-note)) | Only inside a sealed store archive |
| A bar tab's guest label ([ADR-0221](adr/0221-a-bar-tab-is-an-order-without-a-table-that-stays-open.md)) | Yes: usually a name | The store's `subjects` table only, under the tab's order id, where the store has turned `tabs.guest_label` on ([below](#a-bar-tabs-guest-label-dpia-note)) | Only inside a sealed store archive |
| Employees (name, staff code) and PIN hashes | Yes | The cell; the config pull sends id, code, permissions and the Argon2id PIN hash to the store. A store's past configuration versions keep the id alone, and an archived store's configuration names nobody. A person archived for longer than the tenant's `people.archived_kept_days` (off until the tenant sets it), or erased by the Data Protection contact, keeps the id alone as well, in their record and in the audit entries about them ([ADR-0362](adr/0362-what-is-kept-of-a-person-who-has-left.md)). A database backup taken before still holds the name until it expires | The cell, or a hosted edge, runs outside the store's country |
| Console admins (email) and the audit trail | Yes | The cell's PostgreSQL | The cell runs outside the admin's country |
| Store archive (the whole store database) | Yes, sealed (XChaCha20-Poly1305) | The cell's object store, and the off-box backup tier ([ADR-0124](adr/0124-a-store-that-can-be-restored.md)) | The object store or the off-box destination is abroad |
| Cloud database dump | Yes | The off-box destination; each backup records the country it rests in (`BACKUP_COUNTRY`) and warns when that is not the cell's home country | The destination is abroad |
| Translation grid (labels HQ writes) | No | The cell's `translations` table; each store holds a copy in memory and in its state directory ([ADR-0043](adr/0043-translation-grid.md)) | The cell runs outside the store's country |
| Logs | Must not be: logging PII is forbidden ([`AGENTS.md`](../AGENTS.md) §2) | Store disk; the cell's Docker logs | A fork ships logs abroad |
| Metrics and alerts | No | Optional metrics host; one alert webhook URL | The metrics host or the alert URL is abroad |
| Reports, rollups and CSV export | No: counts and money only | The cell; a CSV goes to the admin's browser | An admin downloads from abroad |
| Tenant webhooks | Pseudonymous: they carry the event log without the ids of staff ([ADR-0361](adr/0361-a-webhook-does-not-say-who-on-the-staff-did-it.md)). `subject_id`, a guest, and the device and shift of each act stay | Any HTTPS destination the tenant registers ([ADR-0032](adr/0032-webhooks.md)) | The destination is abroad |
| Courier booking (recipient name, phone, address) | Yes | Sent from the cell to the courier, a processor; each vendor connection records the country its vendor processes data in (`processing_country`) and flags one outside the cell's | The courier processes abroad |
| E-invoice submission (buyer fields) | Yes | Sent from the cell to the e-invoice provider ([ADR-0225](adr/0225-a-vietnamese-store-issues-its-e-invoice-and-the-cloud-submits-it.md)) | The provider processes abroad |
| Hosted edge placement (the whole store) | Yes | Wherever the admin chose; the region is recorded and shown beside the store's country ([ADR-0114](adr/0114-region-is-required-recorded-visible.md)) | The region differs from the store's country |
| HQ reporting across cells | No: only daily aggregates cross a cell boundary, never personal data | Each cell; HQ reads rollups through `/v1` | Always, by design, and only aggregates |

## A delivery order's recipient: DPIA note

[ADR-0215](adr/0215-a-delivery-order-names-its-vendor.md) decision 3. This records what the software
does, as input to the tenant's data protection impact assessment; it is not that assessment.

- **What is collected.** When a delivery vendor's order names who it goes to, three fields: `name`,
  `phone` and `address`, each trimmed and bounded (120, 32 and 500 characters). Nothing else about
  the person, and nothing the vendor sends beyond its order format.
- **Purpose and lawful basis.** Getting the order to the person who placed it with the vendor. The
  basis is the tenant's decision: under Vietnam's PDPD (Decree 13/2023/NĐ-CP) and, where it applies,
  the GDPR, performance of the contract the person made through the vendor is the likely one, and
  the vendor's own notice is where the person was told. The tenant confirms it, and whether the
  vendor's agreement covers it, before a live store takes delivery orders (gate L1/L2 in
  [`gate-register.md`](gate-register.md)).
- **Where it rests.** The cell's `subjects` table (store-postgres migration 0101 adds the store and
  the expiry), never the order relay's queue, an event, a log, a `Debug` print or a webhook. The
  relayed order carries only the `subject_id`. The id is derived from the tenant and the order's
  key, so a vendor's retry keeps no second copy.
- **Who reads it.** The store the order is for, with its `relay_orders` credential, one subject at a
  time (`GET /sync/stores/{store_id}/subjects/{subject_id}`; each read is logged by store and
  subject id, never by value); and the Data Protection contact through the subject-request tool
  ([ADR-0076](adr/0076-subject-request-tooling.md)), which reads, exports and erases it.
- **Retention.** The store's own personal-data retention: the `default_retention_days` its locale
  publishes, from its country pack (365 days in every pack today, each marked a starting value the
  operator must confirm), counted from when the cloud kept the record. The masking cron masks it
  then, whether or not the cloud has a `retention_days` of its own; a store that publishes no
  retention leaves the record to the cloud's period ([ADR-0035](adr/0035-retention-and-pii-masking.md)).
  A shorter period for delivery recipients would be a new setting and the owner's decision.
- **The store's copy.** The store the order is for reads the record once, when it pulls the order, and keeps it in its own `subjects` table with the same `retain_until`, written in the order's transaction; its sweep masks it then. The order's event names only the `subject_id`.
- **What prints it.** Only the delivery slip, once, on the store's receipt printer when the store takes the order. Nothing reprints it.
- **Erasure.** Through the request tool, which masks the cloud's record and puts the `subject_id` on the `erasures` node of the store it was kept for; the store masks its copy and confirms with `data.subject.masked`, and the console shows the erasure pending until it does ([ADR-0206](adr/0206-a-personal-custom-value-stays-on-its-store-and-expires-on-its-own-clock.md) decision 4).
- **Crossing a border.** Only if the cell runs outside the store's country (the table above); a
  Vietnamese store's cell is hosted in Vietnam (gate L6). A cell abroad needs a data transfer
  agreement or the person's explicit consent.

## A delivery recipient typed at the till: DPIA note

[ADR-0265](adr/0265-a-delivery-recipient-typed-at-the-till-stays-on-the-store.md). Input to the
tenant's DPIA, not that assessment. **The owner confirms the DPIA and the legal review before any
production store turns this on.**

- **What is collected.** For a delivery order the store takes itself (by phone at the counter): the
  recipient's `name`, `phone` and `address`, each optional, trimmed, with no control character and
  at most 120, 32 and 500 characters. Nothing else; a note for the rider stays in the order note.
- **When.** Only on a store whose `counter.delivery_recipient` is `DELIVERY_RECIPIENT_ON`, which the
  cloud writes only with a recorded confirmation of a notice naming the lawful basis, this DPIA
  entry and the legal review ([ADR-0169](adr/0169-a-setting-value-can-require-a-recorded-confirmation.md)).
  No template or preset turns it on.
- **Purpose and lawful basis.** Getting the order to the person who asked for it. The likely basis
  is performance of the contract the person asked for (Decree 13/2023/NĐ-CP Art. 17; GDPR
  Art. 6(1)(b)); consent is not assumed. The tenant states the basis in its customer notice, and the
  legal review confirms it.
- **Where it rests.** The store's `subjects` table, under a subject whose id is the order's id:
  never an event, the outbox, a log, a `Debug` print, a kitchen ticket or the cloud. The till shows
  it on that order's screen (`GET /api/orders/{id}/recipient`, `sales.line.add`); each write and
  read is on the audit log by order and person, never by value. Turning the setting off hides every
  recipient at once. Nothing prints it in this release.
- **Retention.** `counter.delivery_recipient_retention_days` from when it was first typed, 30 by
  default (1 to 365), on the record's own expiry, so the store's sweep masks it then; an edit does
  not extend it.
- **Erasure.** Staff clear it by saving it empty, which is how a request at the store is met. A
  request to HQ goes to the Data Protection contact, who erases it by the order's id through the
  store's `erasures` node; the store confirms with `data.subject.masked`
  ([ADR-0206](adr/0206-a-personal-custom-value-stays-on-its-store-and-expires-on-its-own-clock.md)
  decision 4). The cloud holds no copy.
- **Crossing a border.** Only inside a sealed store archive, in the cell's object store and the
  off-box backup tier. A Vietnamese store's cell is in Vietnam (gate L6). A cell, object store or
  backup destination outside Vietnam is a cross-border transfer: it needs a data transfer agreement
  (Decree 13/2023 Art. 25 transfer impact assessment) or the person's explicit consent before the
  setting is turned on there.

## A bar tab's guest label: DPIA note

[ADR-0221](adr/0221-a-bar-tab-is-an-order-without-a-table-that-stays-open.md) decision 2. Input to
the tenant's DPIA, not that assessment.

- **What is collected.** One label of at most 32 characters, typed by staff beside a tab's number to
  find it again, usually a guest's first name. Nothing else. A guest who wants no name gets a number.
- **When.** Only on a store whose `tabs.guest_label` is `GUEST_LABEL_ON`, which the cloud writes only
  with a recorded confirmation of its notice naming the lawful basis and this entry
  ([ADR-0169](adr/0169-a-setting-value-can-require-a-recorded-confirmation.md)). No template turns it
  on. Under Vietnam's PDPD (Decree 13/2023/NĐ-CP) the tenant records its lawful basis and this DPIA
  entry before turning it on.
- **Where it rests.** The store's `subjects` table, under a subject whose id is the tab's order id:
  never an event, a log, a `Debug` print, a kitchen ticket or the cloud. Every till of the store
  reads it beside the tab's number (`GET /api/tabs`); turning the setting off hides every label.
- **Retention.** The store's `default_retention_days` from when the label was first typed, by the
  store's own sweep; staff clear it at any time by saving an empty label, which is also how a
  guest's erasure request is met at the store.
- **Crossing a border.** Only inside a sealed store archive.

## B10.4: the decision the owner owes

Roadmap-v3 B10.4 (data residency, legal and a pentest) is operations and law, not code. Phase 9
of roadmap v4 records here what is decided and what is still the owner's to decide. **This is not
legal advice.** Every legal requirement below is to be confirmed by legal counsel or the DPO.

**Already decided.** On 2026-10-14 the owner decided that the cloud for Vietnamese stores is
hosted in Vietnam, so their data does not leave the country of collection
([`gate-register.md`](gate-register.md) **L6**). The pilot is in Vietnam. For the pilot, residency
is therefore a deployment check, not an open decision: the pilot's cell must run on a VPS in
Vietnam, and its `[cell]` section must say so. The *lawful basis*, the DPIA, the retention periods
and consent (L1, L2, L6) are still owed by legal and the DPO.

**Still open: three decisions.**

1. **Where Japan's and India's stores are hosted** (gate **X3**). The choice is between:
   - **(a) one cell per country** (Japan in Japan, India in India). Personal data stays in its
     country of collection. This costs one more VPS and one more deploy per country. The framework
     supports it today: each cell is one VPS, and an activation code names its cell;
   - **(b) one regional cell** (for example Singapore) serving several countries. Each store's
     personal data then crosses a border. Under APPI and under India's DPDP Act 2023 this needs
     whatever those laws require for a transfer abroad, as legal confirms. The console warns
     on each such store and records who accepted it (L3a);
   - **(c) Japan's and India's stores in the Vietnamese cell.** The same crossing as (b), and
     Vietnam's Decree 13/2023 then governs the cell's operator too, as legal confirms.

   The recommendation, as AI-generated analysis for the owner and not a decision, is **(a)**. It
   needs no transfer basis, and it uses the cell model the framework already has. Nothing has to be
   decided before the Vietnam pilot. Japan and India go live only after their registrations (X1,
   X2) anyway.
2. **Which processors handle personal data abroad.** These are the e-invoice provider (not chosen
   yet, roadmap-v4 phase 7), the delivery vendors and the couriers. Each connection records its
   `processing_country`, and the console flags one outside the cell's country. For each one the
   owner, with legal, confirms that a data processing agreement exists and, where the processor is
   abroad, the transfer basis (L3).
3. **The independent pentest** (gate **L5**). The owner chooses a firm and a date. The scope is
   [`security-review.md`](security-review.md) §9 together with
   [`security-review-overhaul.md`](security-review-overhaul.md) §12. The recommendation, as
   AI-generated analysis for the owner and not a decision, is to run it on the pilot's own cell,
   with the pilot's release and package, **before the first store takes real money**, and to fix
   every High or Critical finding it reports before go-live.

## The mechanisms the framework gives

- **A cell knows its country.** The `[cell]` section of `cloud.toml` names the cell's home country
  and the country its servers run in; the console's Fleet screen warns when they differ.
- **A store in another country is visible.** The store hub shows the warning and records who
  accepted it, why, and when (`store.cell_country.acknowledge`).
- **Backups and vendors say where they are.** `BACKUP_COUNTRY` and a vendor connection's
  `processing_country` are recorded and flagged when they differ from the cell's home country.
- **Personal data is kept out of the event stream** by the compiler, and subject requests (access,
  erasure) are served by the request tool, including in backups
  ([`guides/data-subject-requests.md`](guides/data-subject-requests.md)).
- **More cells are possible.** Each cell is one VPS ([`deploy/README.md`](../deploy/README.md)); an
  activation code names the cell that issued it, and a wrong cell answers with the right one's
  address ([ADR-0181](adr/0181-the-activation-code-names-its-cell.md)).

## Multi-cell: what is built, and what waits for a second cell

Everything a single cell needs is built. The pieces below are needed only once a second cell runs in
production, and are deliberately **not built until then**, so that they are designed against a real
need rather than a guess ([`design-principles.md`](design-principles.md), YAGNI):

| Waits for | Trigger |
|---|---|
| A store moving its cell by a signed notice ([ADR-0182](adr/0182-a-signed-cell-moved-config-node.md), C9) | A tenant must move between two live cells |
| A store finding its cell from the code's prefix by itself (today the technician points it at the right cloud) | Mis-pointed activations become a real support cost |
| One sign-in for the consoles of every cell | People administer more than one live cell |
| Master data (menus, tax rules, roles) authored once for several cells | The same catalogue must be published to more than one live cell |
| One deploy workflow over every cell, in canary order | A second cell is deployed |

Each of these starts with an ADR when its trigger is met.
