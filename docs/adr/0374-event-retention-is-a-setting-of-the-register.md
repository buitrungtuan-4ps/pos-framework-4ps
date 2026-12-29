# ADR-0374 — How long a store keeps its events is a setting of the register

**Status** Accepted 2026-12-29 (design review, delegated by the owner) · **Owner** @maintainers-architecture · **Date** 2026-12-29 · Amends
[ADR-0145](0145-the-edge-keeps-events-until-synced-and-n-days-old.md) decision 3 (where N is
written) and [ADR-0169](0169-a-setting-value-can-require-a-recorded-confirmation.md) decisions 1 to 3 (what
may need a confirmation) · Relates to
[ADR-0160](0160-everything-a-store-runs-differently-is-published-configuration.md),
[ADR-0308](0308-events-stay-hot-for-a-configured-time-then-a-month-is-archived.md),
[ADR-0318](0318-a-setting-may-be-written-for-a-country-the-stores-published-country.md),
[ADR-0323](0323-settings-are-authored-then-published.md)

## Context

- ADR-0145 lets HQ say for how many days a store's PC keeps an event after it has synced: 90 by
  default, 30 to 3650. It is `retention.event_log_days`, on a node of its own.
- That node is written by its own route, `PUT /admin/config/retention`, for one store at a time, and
  goes live on the press. It is the last value of its kind outside the settings register: a chain in
  a country that wants a longer window sets it store by store, and a store opened later starts at 90.
- It has its own console screen, which repeats the bounds and the default the cloud already holds.
- The shorter the window, the less a store can give back if the cloud loses data. It is worth a
  second look before it goes live, and the publish offers none.

## Options considered

| | Option | Against it |
|---|---|---|
| A | **A setting of the register, `retention.event_log_days`** | One more row in the register |
| B | A ninth draft node, as `origins` became (ADR-0343) | A review, but still one store at a time, and a form with bounds of its own |
| C | Leave it | A chain cannot say it once, and it goes live on the press |

**A.** `counter.delivery_recipient_retention_days` is already a number of days in the register, so
nothing new is needed to hold, check or draw this one.

## Decision

1. **`retention.event_log_days` is a setting**: a whole number of days, 30 to 3650, default 90, no
   preset, at tenant, brand, country, store-group or store scope. The most specific scope wins, as for
   every setting.
2. **It is authored, reviewed and applied like any other** (ADR-0323): saving publishes nothing, and
   the review shows the old and the new number before it goes live. The permission stays
   `console.config.publish`.
3. **Lowering it is said in words and confirmed.** The console says how many stores would delete events they
   still hold, and that this cannot be undone on a store. The write needs ADR-0169's recorded confirmation, and
   the audit entry holds the notice and that number of stores.
   - `Confirm` can only name a value, and no single number is the one to confirm. It gains a second form: a
     setting is confirmed **when it is lowered**.
   - A write lowers it when at least one store it reaches would run a smaller number than it runs now, a store
     with none running the default. Clearing a value can do that too, so a clear asks the same.
   - Without the confirmation the write is refused, `400` with `CONFIRMATION_REQUIRED`. ADR-0169 decision 3's
     check on every other write of a store's configuration compares the two numbers in the same way, and a
     rollback leaves the setting as it is (ADR-0344 amendment 1).
4. **`GET` and `PUT /admin/config/retention` stay until the owner has answered #2046.** `GET` answers what the
   store runs. `PUT` writes nothing and answers `409`, naming the Settings area. The Store settings screen, which
   held only this value, is removed, and the value is edited in the Settings area.
5. **What the store does is unchanged.** The node, its field, its bounds and ADR-0145's three
   conditions stay as they are: an event is deleted only when it is synced, older than N days, and
   nothing open depends on it. The cloud's archive (ADR-0308) reads the same published number.
6. **A country pack does not seed it.** This is the window in which the cloud can be rebuilt from its
   stores, not the time the law asks a business to keep its records, which is the cloud's to meet
   (ADR-0308). A country's own number is a choice HQ writes at country scope.

## Consequences accepted

- One value written at tenant scope changes the window of every store that has none of its own.
  Lowering it lets each of those stores delete synced events older than the new number at its next
  hourly sweep, and that cannot be undone on the store. The cloud still has those events: they are
  deleted only once synced.
- **Until there is an encrypted backup off the cell's own machine, the stores are the only other copy.** If the
  cell loses its data, it is rebuilt from what each store still holds, and nothing older than this number comes
  back. Lowering it shortens what can be recovered.
- A store that moves to another brand, group or country runs that scope's number at its next settings publish.
  Nobody wrote a value then, so nobody is asked to confirm.
- Raising it delays the cloud's archive, which waits until a month is out of **every** store's window
  (ADR-0308). One number at tenant scope makes a long window easier to choose for a whole chain.
- No event, protocol, port or migration change. The register's generated table gains a row, and the
  catalogue's `confirm` a second form.
- **Multi-country:** the number may differ by country with no code. **Performance:** nothing new is
  read; one form and one screen go. **UX:** one place and one way to change what a store runs.
- **Personal data.** Names are held apart from events and masked on their own clock (ADR-0107). Events do carry
  the ids of staff and of subjects, for as long as this number says. The figure is the tenant's Data Protection
  contact's to give, and no text of the product recommends one.
