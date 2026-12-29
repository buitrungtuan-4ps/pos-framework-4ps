# ADR-0374 — How long a store keeps its events is a setting of the register

**Status** Proposed · **Owner** @maintainers-architecture · **Date** 2026-12-29 · Amends
[ADR-0145](0145-the-edge-keeps-events-until-synced-and-n-days-old.md) decision 3 (where N is
written) · Relates to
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
3. **`GET` and `PUT /admin/config/retention` and the Store settings screen are removed**, before
   launch, as ADR-0352 allows. The value is edited in the Settings area.
4. **What the store does is unchanged.** The node, its field, its bounds and ADR-0145's three
   conditions stay as they are: an event is deleted only when it is synced, older than N days, and
   nothing open depends on it. The cloud's archive (ADR-0308) reads the same published number.
5. **A country pack does not seed it.** This is the window in which the cloud can be rebuilt from its
   stores, not the time the law asks a business to keep its records, which is the cloud's to meet
   (ADR-0308). A country's own number is a choice HQ writes at country scope.

## Consequences accepted

- One value written at tenant scope changes the window of every store that has none of its own.
  Lowering it lets each of those stores delete synced events older than the new number at its next
  hourly sweep, and that cannot be undone on the store. The cloud still has those events: they are
  deleted only once synced.
- Raising it delays the cloud's archive, which waits until a month is out of **every** store's window
  (ADR-0308). One number at tenant scope makes a long window easier to choose for a whole chain.
- No event, protocol, port or migration change. The console's OpenAPI document loses two operations,
  and the register's generated table gains a row.
- **Multi-country:** the number may differ by country with no code. **Performance:** nothing new is
  read; one form and one screen go. **UX:** one place and one way to change what a store runs.
- Personal data is not affected: it is held apart from events and masked on its own clock (ADR-0107).
