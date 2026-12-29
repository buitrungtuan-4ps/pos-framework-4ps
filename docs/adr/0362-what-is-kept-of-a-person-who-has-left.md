# ADR-0362 — What is kept of a person who has left

**Status** Accepted 2026-12-29 by the owner · **Owner** @maintainers-cloud · **Date** 2026-12-29 · Extends
[ADR-0035](0035-retention-and-pii-masking.md) and [ADR-0070](0070-people-and-access.md) to staff · Relates to
[ADR-0306](0306-config-history-lives-in-its-own-table-and-an-up-to-date-poll-reads-only-the-head.md),
[ADR-0344](0344-each-config-node-declares-its-permission-and-every-write-path-holds-to-it.md)

## Context

An employee is archived, never deleted, so that sales and shifts still name somebody. Everything else stays
with them for ever: the name, the staff code and the hash of the PIN. Each store's configuration history holds
the same three in up to 100 past versions, and the console's audit trail holds the staff code, never the name,
for each change to the person. No period ends this and no tool erases it.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Delete the person | Reports, shifts and invoices point at nobody |
| B | Keep all of it until somebody asks | It is what happens today, and nothing can answer the request |
| C | **Drop what has no use at once, and mask the rest after a period** | Masking is one-way |

**C.**

## Decision

1. **Archiving a person drops their PIN's hash**, in the same write. Restoring them needs a new PIN, and a PIN
   is set only for an active person.
2. **A past configuration version keeps no names, codes or hashes.** The transaction that publishes a new
   version replaces each member of staff in the one before it by their id. A rollback already takes staff from
   the live records and not from the version (ADR-0344). A store that is behind is sent the staff list whole.
3. **A person archived for longer than the tenant's period has their name and code masked**, by a daily sweep,
   once, and the code in the audit entries about them with it. The id stays, so every report still reconciles. `people.archived_kept_days` is the period.
   **It is off until the tenant sets it**, and the console says so and counts whom a period would mask.
4. The Data Protection contact may mask one archived person at once, audited, as for any other subject
   (ADR-0076).

## Consequences accepted

- Somebody archived by mistake needs a new PIN.
- After masking, a report shows an id where it showed a name.
- The audit trail still names, by their email, whoever acted in the console. That is another person's data
  with its own purpose, and is not decided here.

## To be confirmed by legal and HR

- The period, per country. Labour, tax and social-insurance rules may require some records of a person for
  years, and may require them somewhere other than this system.
- Whether the staff id that stays in the event log is personal data once the name is masked.

## Amendment 1, 2026-12-29: an archived store names no staff

Decision 2 cleans past versions. The current version of an archived store was still its last one, with the
names, staff codes and PIN hashes of everybody who worked there, and nothing published to it again when they left.

1. **Archiving a store publishes an empty staff list to it**, in the same request. Whatever publishes its people
   while it is archived publishes nobody.
2. **Restoring it publishes the live staff list**, in the same request: who is assigned there now, with the PINs
   they have now, and not who was there before.
3. **Neither can be forgotten.** The write that changes the store's status also queues its people. If the publish
   fails, the people republisher (ADR-0158) tries again every few minutes until it succeeds.

Consequences accepted:

- An archived store's server may still ask the cloud for its configuration, and still sends its events. It is
  told that nobody works there, so nobody can sign in at its tills. A store is archived after its last shift is
  closed, and the console says so.
- Between a restore whose publish failed and the next try, nobody can sign in there.
- A server that is switched off keeps what it last held on its own disk until it connects or is wiped.
