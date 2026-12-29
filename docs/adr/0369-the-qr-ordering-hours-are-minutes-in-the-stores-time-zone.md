# ADR-0369 — The QR ordering hours are minutes of the day in the store's time zone

**Status** Accepted 2026-12-29 (design review, delegated by the owner) · **Owner** @maintainers-architecture · **Date** 2026-12-29 · Amends
[ADR-0057](0057-qr-ordering.md) · Changes the published `qr` node (`pos-proto`)
· Relates to [ADR-0255](0255-a-qr-orders-automatic-send-keeps-the-hours-the-store-sets.md),
[ADR-0352](0352-what-is-published-starts-at-launch-and-code-for-earlier-data-is-removed.md)

## Context

`qr.business_hours` holds a whole opening hour, a whole closing hour and an offset from UTC in minutes. A
store cannot open at 10:30. Where a country keeps daylight saving, the offset is wrong for half the year, so
QR ordering opens and closes an hour off until someone edits it twice a year. The rest of the node, the menu's
sale windows and the store's business day already read the store's own time zone.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Add minute fields beside the old ones, which apply when the new are absent | Two ways to say one thing, kept for data that does not exist yet |
| B | **Replace the object with two settings, as ADR-0255 writes a daily window** | Whoever tried the old fields sets the hours again |
| C | A list of windows for each day of the week | A new setting kind and editor, for a need nobody has stated |

**B.** Nothing is in production, and no line of `docs/snapshots/` names the old fields (ADR-0352 decision 1).

## Decision

1. **Two settings replace `qr.business_hours`**: `qr.open_from_minute` and `qr.open_until_minute`, whole
   minutes after the store's local midnight, 0 to 1439. The window is `[from, until)`. A `from` later than
   `until` wraps past midnight, and equal values mean always open. Both default to 0: always open, as today.
   The console shows the pair as it resolves for the store, and says "always open" in words when the two are
   equal.
2. **They are read in the store's time zone**, `locale.timezone`, never an offset. A store whose zone is absent
   or unknown is taken as open, as its menu's sale windows are, and staff still see each order first where the
   store asks for that.
3. **The store ignores the old object in a published node**; a test shows such a node reads as always open.
   `PUT /admin/config/qr` refuses a body that carries it.

## Configuration

The two settings above, scoped like the other `qr` settings, with their words in the console's register.

## Consequences accepted

- One window a day. Different hours by weekday need a later record.
- On the two days a year the clocks change, a window that starts inside the skipped or repeated hour follows
  the clock on the wall.
- The console's opening hour, closing hour and offset fields become two times of day.
