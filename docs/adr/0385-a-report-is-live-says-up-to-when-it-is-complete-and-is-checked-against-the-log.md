# ADR-0385 — A report is live, says up to when it is complete, and is checked against the log

**Status** Accepted 2026-12-31 (design review, delegated by the owner) · **Owner** @maintainers-architecture · **Date** 2026-12-31 · Extends
[ADR-0036](0036-materialised-rollups.md), [ADR-0068](0068-fleet-liveness.md) and
[ADR-0073](0073-alerting.md) · Relates to
[ADR-0195](0195-the-cloud-wakes-a-store-to-pull-its-config.md),
[ADR-0309](0309-the-clouds-background-jobs-run-on-one-node-under-a-postgresql-lease.md),
[ADR-0357](0357-the-rollup-reset-empties-the-stores-rows.md),
[ADR-0381](0381-a-store-compares-its-log-with-the-clouds-once-a-day.md),
[ADR-0384](0384-a-report-counts-an-event-once-by-its-id.md)

## Context

A report shows what the cloud has counted, and nothing about what it has not. If three stores of a thousand
are offline, the chain's total is short and looks whole. Figures are up to 30 seconds old, and a screen shows
the ones it opened with. Nothing compares a figure with the events it came from after it was written.

## Options considered

| Question | Option | Pros | Cons |
|---|---|---|---|
| How does the projector hear of events | `NOTIFY` in the append | No polling | Its commits queue behind one lock for the whole database, on the busiest path; a listener can die in silence |
| | A signal inside the process | Nothing to run | Ingest and projector may be on two nodes |
| | **Ask four times a second which logs are ahead of their cursor** | One small query for the whole cell; any number of nodes; a missed answer comes back in the next | Up to 250 ms of waiting |
| How does a screen hear | It asks every few seconds | Simple | Each open console costs requests all day, and waits half the interval |
| | A WebSocket | Both directions | Nothing to send up |
| | **Server-sent events that name the stores that changed; the screen reads its figures again through the route it has** | One permission check for figures, in one place; one reader of the database per node, however many consoles | A held connection for each open screen |
| What is a day checked against | The whole log every night | Simplest to trust | 90 days of 4,000 events for 1,000 stores is 360 million events a night |
| | **The events of the day and its neighbours, wider only if they differ** | About three days of events for a day checked | Two steps |

## Decision

1. **Counted as it arrives.** An append writes the store's newest position on its log head. Every 250 ms the
   projector asks which stores' newest position is past their cursor and projects those. The sweep of every
   `projector_interval_secs` stays: it covers a store whose pass failed, which is not tried again before it,
   and the custom values.
2. **The screen follows.** `GET /admin/reports/live` answers server-sent events for a tenant, or for one of
   its stores, with the permission the report reads have. The tenant comes from the session, never from the
   request. A stream names only stores whose reports its listener may read. One session holds at most five
   streams. An event carries store ids and no figure. A node
   reads the cursors four times a second while anybody listens, once for all its listeners. A stream ends
   after five minutes, so that signing in and permissions are asked again; the browser opens the next. A node
   holds at most 2,000. Without a stream the screen reads every 30 seconds.
3. **How often a screen reads.** At once for the first change; then a store's figures at most once a second
   and a chain's at most once in five. A hidden tab closes its stream and reads when it is seen again.
4. **Up to when a store has reported.** The heartbeat says how long ago, by the store server's own running
   clock, it found nothing waiting, and names the last event it had committed then. The cloud takes that time
   off its own, and counts the store as reported only if it holds that event and has counted it. A store counts as reported for a window if that time is within
   three minutes of now, or later than any time zone could end the window's last day, and if everything the
   cloud received from it is counted.
5. **`GET /admin/reports/coverage`** answers for one store or all active ones: the time up to which every
   store has reported, how many there are, and each store that is not whole with its reason: `BEHIND`,
   `OFFLINE`, `COUNTING`, `EVENTS_MISSING` (ADR-0381 decision 6) or `FIGURES_DIFFER`. A store that has never
   made contact has sold nothing the cloud could know of, and is only counted as not started.
6. **Beside the figures.** Every report in the console says "Complete up to 14:32", or in a warning "Not
   complete: 3 of 1,000 stores", with the list. If the coverage cannot be read it says that, never nothing.
   Each export has two more columns, `reported_until` and `complete`.
7. **A closed day is checked.** A leased job looks once an hour, so that each country's night is its own. A
   day is due when it is closed and its row was written since its last check. The check folds the log again,
   by the folds the reports use, up to the cursor its row was read at, and compares every figure.
   It starts from the day and one on each side; if that differs, `kept_days` on each side, then the whole
   log; each in the order of arrival, then in the order of ids. The check does not read `rollup_folded`; it
   leaves out a repeated id by itself. A day found equal at any step is equal. A day that still differs when
   the widest step is folded in the order of arrival is the difference. Where the log no longer reaches back
   to the store's first event, a difference at the widest step is reported as "cannot be checked", not as
   `FIGURES_DIFFER`. The console says no more than "equal to the log".
8. **A difference is the alert `reports_differ`** (Critical), with the store, the day and the figures. It
   carries the button that builds the store's reports again, the reset of ADR-0357 with its permission and
   its refusal. The alert clears when the day is found equal. A reset is refused for a store with an archived
   month (ADR-0357), so HQ may acknowledge the alert with a reason, audited, as `events_missing` does
   (ADR-0381 decision 6).
9. **On request** `POST /admin/stores/{store_id}/reports/check` makes a store's days in a window due at once,
   with the permission the reset has.

## Configuration

None. `projector_interval_secs` keeps its meaning as the fallback. The times above are constants.

## Consequences accepted

- The check proves that figures equal the cloud's log. That the log equals the store's is ADR-0381's work;
  the two together are the claim that a report is right.
- It uses the same folds, so it finds a lost, doubled or damaged figure and not a wrong rule.
- A day in an archived month is not checked until the month is restored.
- While a reset builds a store again, its reports read short, and say `COUNTING`.
- A store server whose release does not yet say when it found nothing waiting has no time to show, and its
  reports say so. A cloud that does not know the field ignores it.
- A chain's screen can be five seconds older than the newest sale.

## Amendment 1, 2027-01-01: a batch of events says it too

To decision 4. A batch of events that is all the store had waiting makes the same statement, its last event
being the one named, so the time keeps up while a store sells. Only the link that sends the outbox makes it:
events the daily comparison sends again say nothing of what waits. The age also counts the 15 seconds a
request may take at most, so the time the cloud works out is not later than the moment the store looked. The
exception is a request the cloud reads only after the store gave up on it: its time can be too late by that
delay, and an event committed in the meantime is missing from the log until the store's next batch brings it.

## Amendment 2, 2027-01-01: the stream's tenant is the one the request names

To decision 2. "The tenant comes from the session, never from the request" cannot hold: a console session
belongs to an admin and to no tenant, and every report route takes the tenant from its request and asks for
the role's permission. The stream does the same. It names only the stores of that tenant, which the report
routes would answer for too, so it tells nobody of a store whose reports they may not read. Tying a session
to a tenant would be a change of permissions and is not decided here.
