# ADR-0377 — A vendor's or partner's order the store was not handed expires, and its sender is told

**Status** Proposed · **Owner** @maintainers-architecture · **Date** 2026-12-29 · Extends
[ADR-0348](0348-a-guests-order-is-refused-while-the-store-is-silent-and-an-unhanded-one-expires.md) · Amends
[ADR-0061](0061-order-relay.md) and [ADR-0215](0215-a-delivery-order-names-its-vendor.md) decision 4 ·
Relates to [ADR-0309](0309-the-clouds-background-jobs-run-on-one-node-under-a-postgresql-lease.md),
[ADR-0367](0367-a-queued-orders-content-is-dropped-once-the-store-has-answered.md)

## Context

ADR-0348 gave a guest's QR order an end. A delivery vendor's or a partner's order still waits without one: a
store back after three hours cooks what a rider gave up on long ago, and the sender was never told.

How a refusal reaches a sender today, read in the code:

- **Staff refuse an order the store took.** The store posts a reject to `/sync/stores/{store_id}/delivery/answers`
  and the cloud calls the vendor. The route needs the store's credential, finds the vendor's reference from
  an order the store **accepted**, and cites a reason from the tenant's own list.
- **The store's server refuses the order itself.** The refusal is recorded in the queue. The vendor hears it
  only as the answer to its webhook, if that is still parked (3 seconds unless set) or is sent again.
- **A partner reads `GET /v1/orders`.** Pending, refused and unknown all answer `404`.

So an expired order cannot use the store's path as it stands: no store calls, no order was accepted, and no
listed reason says "store unavailable". What can be shared is the part below the route: the connection, its
connector's signed request, the guarded call and the run it records.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Leave it to the vendor's own window | Each vendor's differs, and the store still cooks the order when it returns |
| B | Expire at the pull or a read only, as QR does | Nobody reads a vendor's order while the store is away, so nobody is told |
| C | **ADR-0348's expiry, and a job that expires what nobody reads and tells the vendor** | Two columns and one more leased job |

**C.**

## Decision

1. **One setting, `order_relay.queued_order_expiry_secs`**, in the settings register, from tenant down to
   store: 600 unless set; 0, or 60 to 86,400; 0 never expires. It sits on the node the relay already reads,
   which joins the node register. QR keeps its own. It measures only the wait to be handed to the store's
   server, not when the food is wanted. **600 is a proposal the owner may change.** It should be shorter than
   the vendor's own window.
2. **The row's life is ADR-0348 decisions 2 to 4**: `expires_at` fixed at send, handed over or expired and
   never both, and one handed before and now past its time pulled as `late`, of which the store makes nothing
   new. The outcome is rejected, class `expired`.
3. **A leased job runs each minute.** It expires every overdue row never handed over, by the same conditional
   update as the pull, a bounded page at a time. Expiring never waits for a vendor.
4. **The vendor is told by the cloud.** The row keeps the order's `vendor_id`. The statement that records
   `expired`, whoever runs it, also marks a refusal as due, so a crash loses none. The job then sends a reject
   through the shared part of the store's path, with the same deadline and `Idempotency-Key`, and clears the
   mark. It tries each minute for ten minutes, then stops and logs the cloud's own id. Each try is a run of
   the connection (ADR-0270).
5. **The reason is a word of the framework's, "store unavailable"**, beside the tenant's listed ones in the
   cloud's answer type. Each connector writes it as its vendor's own code. Nothing changes on the wire
   between store and cloud.
6. **For a vendor, expired is final.** The same reference sent again answers `409` with the recorded refusal.
   Opening it again could cook an order the vendor has already cancelled. ADR-0348 decision 5 holds for a
   partner, who is not called: the same reference sent again is a new send.
7. **A partner can read a refusal.** `GET /v1/orders` answers `409` for a refused order, its `details`
   naming `ORDER_EXPIRED` or `ORDER_REFUSED`, and keeps `404` for one pending or unknown.
8. **HQ sees it.** A Warning alert per store gives the count of vendor and partner orders expired in the last
   24 hours, and clears after that.

## Not decided

For the owner:

- Whether a vendor's or partner's order is refused at once while the store is silent, as a guest's is.
- Whether the till shows how many orders expired while it was offline.

For the design review: whether a refusal by the store's own server that comes after the webhook's wait is also
sent to the vendor. It has the same gap, and the mark of decision 4 would close it.

How long the rows are kept stays ADR-0367's setting; the figure is for the Data Protection contact.

## Consequences accepted

- Two columns on `order_queue` (`vendor_id`, and when a refusal became due) and an index
  over waiting rows by `expires_at`, in the baseline.
- An order can wait up to a minute past its time before the vendor hears.
- A vendor that takes no answers, or stays unreachable for ten minutes, learns it from its own window or by
  sending again. If it still sends a rider, there is no food.
- Money a guest paid in the vendor's app is the vendor's to return; the store has no bill for the order.
- An order handed over and never acknowledged does not expire, as in ADR-0348.
- The new setting's register entry is in `pos-proto`, which needs the owner's review.
