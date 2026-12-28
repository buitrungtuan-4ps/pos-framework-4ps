# ADR-0348 — A guest's order is refused while the store is silent, and one the store was not handed expires

**Status** Accepted 2026-12-28 (design review, delegated by the owner) · **Owner** @maintainers-architecture · **Date** 2026-12-28 · Extends
[ADR-0057](0057-qr-ordering.md) and [ADR-0061](0061-order-relay.md) · Relates to
[ADR-0012](0012-qr-ordering-via-cloud.md), [ADR-0116](0116-the-qr-hold-is-derived-and-it-gates-firing.md),
[ADR-0160](0160-everything-a-store-runs-differently-is-published-configuration.md),
[ADR-0247](0247-a-guest-or-vendor-order-reaches-the-kitchen-as-the-store-chooses.md)

## Context

ADR-0012 and ADR-0057 refuse a guest's order while the store is offline. The cloud reads "online" from the
published switch `order_relay.enabled`, not from the store's contact. A guest's order for a store whose link
is down is therefore queued. The guest is told after `wait_ms` to ask a member of staff, and the order stays
in `order_queue` with no age limit. When the link returns the store pulls it, and under
`AUTO_ACCEPT_AND_FIRE` the kitchen makes it, after staff served the table by hand. ADR-0061 keeps the queue
on purpose for marketplace orders, whose sender cannot walk to the counter.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Refuse on a silent store only | Contact is up to three minutes old, so orders still queue at the start of an outage |
| B | Expire by a sweep, or by the store comparing the order's own time | A sweep races the pull; the store's clock and the guest's phone are not the cloud's |
| C | Expire where the status changes, with no hand-over mark | The store makes an order before it acknowledges, so one order can be both expired and cooked |
| D | **Refuse on silence; fix the expiry on the row at send; expire only a row the store was never handed** | Two columns, and a flag the store must honour |

**D.**

## Decision

1. **Silence refuses, on the QR channel only.** A send is refused as `StoreOffline` when the relay switch is
   off, or when the store's `last_seen_at` is older than `qr.offline_after_secs` by the cloud's clock. The
   guest's menu read gives the same answer. A store with no liveness row has never called and is silent. A
   liveness read that fails admits the send and is logged: decision 2 bounds what gets through.
2. **The expiry is fixed at send.** A QR order is queued with `expires_at`, the database's time plus
   `qr.queued_order_expiry_secs`. Other channels queue with none and wait as ADR-0061 has it. A changed
   setting applies to orders sent after it.
3. **A row is handed over or expired, never both.** The pull runs one transaction: it expires every pending
   row with `expires_at` past and `handed_at` null, then stamps `handed_at` on the rows it returns. Expiry is
   one conditional update on those same three facts, and it is also run on the one row a guest's status read
   or repeated send names. There is no sweep. A handed row is never expired by the cloud; only the store's
   acknowledgement ends it.
4. **A row handed before and now past its expiry is pulled as `late`.** The store may hold it from a pull
   whose answer was lost. For a late row the store looks the reference up and makes nothing: it acknowledges
   the order it holds, or acknowledges `expired`. It reads no clock and no setting for this.
5. **Expired is a refusal the guest can act on.** It is stored as a rejected outcome of class `expired`. The
   status answers `GUEST_ORDER_STAGE_REFUSED` with refusal `UNAVAILABLE`, ended. A repeated send of the same
   reference opens the row again as a new send with a new expiry, since the store never saw it, and passes
   decision 1 first. The guest page does not change.

## Configuration

Both on the `qr` node, read through `PublishedQr` by the cloud. A value outside its bounds reads as the
default.

| Setting | Default | Values | Meaning |
|---|---|---|---|
| `offline_after_secs` | 180 | 0, 90 to 3600 | Silence after which a send is refused; 0 never refuses for silence |
| `queued_order_expiry_secs` | 60 | 0, 10 to 3600 | How long a queued QR order may wait to be handed over; 0 never expires |

180 is three heartbeats. 60 is longer than a link's blip and shorter than staff take to reach the table and
key the order. These defaults change behaviour: ADR-0012 already promised the refusal.

## Consequences accepted

- A store whose contact fails while its order pull works refuses guests until it is seen again. The
  configuration pull and the heartbeat both count as contact, so both must fail.
- A guest whose order was handed over and not acknowledged reads "received" until the store answers.
- A store server older than decision 4 makes a late row as it does today. That needs the pull's answer to be
  lost at the moment an outage starts.
- An expired row stays in the table as a reported refusal until retention removes it.
- A status read may write one row.
