# ADR-0379 — A guest's network address has a budget beside the table's, and is held only in memory

**Status** Proposed (the design was reviewed 2026-12-29; it waits for the data protection contact, and no
code is written until they have answered) · **Owner** @maintainers-architecture · **Date** 2026-12-29 · Extends
[ADR-0283](0283-the-guest-page-gets-its-own-host-a-kiosk-is-locked-to-its-address-and-vendor-webhooks-are-limited-after-the-signature.md)
decision 3 and [ADR-0317](0317-a-guest-follows-their-order-on-a-bounded-stream-and-the-table-limit-can-be-shared.md)
decision 6 · Relates to [ADR-0035](0035-retention-and-pii-masking.md),
[ADR-0090](0090-tls-postures.md), [ADR-0160](0160-everything-a-store-runs-differently-is-published-configuration.md)

## Context

A guest request is held to its table's budget, which the store sets. That budget can be read only after the
token is verified and the store's configuration is found. A budget per client address, as other routes have,
applies before that. A guest's address is personal data of a customer, so how it is held is decided before it
is counted.

## Options considered

| | Option | Against it |
|---|---|---|
| A | The table's budget alone | It says nothing until the store is known |
| B | A limit in the reverse proxy | Each deployment's proxy differs, some deployments bring their own, and its logs would hold the address |
| C | A budget per address in PostgreSQL, shared by the replicas | It writes a customer's address to disk and into every backup |
| D | **A budget per address in the process's memory** | Each replica counts apart, and a restart forgets |

**D.** A hash of the address was considered in place of the address. There are few enough addresses to try them
all, so a hash is still personal data and would only look safer.

## Decision

1. **One budget per client address** for everything under `/v1/qr/` and the store page `/qr/s/`, taken in one
   step before the token is verified. It joins the throttle that `/sync` and `/connectors` already pass. Past
   it the answer is `429` with `Retry-After`. The table's budgets stay as they are, after it.
2. **The figures are the deployment's**, in the `[guest_qr]` table of `cloud.toml`, because no store is known
   yet: `address_requests`, 12,000 unless set, and `address_window_secs`, 60 unless set; `address_requests = 0`
   turns it off. All the guests of a restaurant usually share one address, and a mobile carrier's address is
   shared by guests of many. A following guest asks 12 times a minute; 12,000 is 1,000 of them on one address.
   **It is a proposal**, to be measured with the load driver before a pilot.
3. **The address** is the one `trusted_proxy_hops` picks, as for the other budgets. The guest host passes the
   same number of proxies as the rest, or `[guest_qr]` sets `trusted_proxy_hops` of its own. An IPv6 address is cut to
   its first 64 bits, which is one household or one shop. Requests with no address are not
   counted, and a log line and the task's health say so.
4. **How it is held.** As the key of a counter in the process's memory, and nowhere else: not in a database, a
   file, a backup, a metric, an event or a log line, not even at a refusal. A sweep each second drops an
   address once its last counted request has left the window, whether or not another request comes. A restart
   drops all of them. At most 50,000 addresses are held; past that an address not yet held is let through
   uncounted, and a log line says so with the number of addresses only.

## Consequences

- The address is held for at most the window and one second. It takes part in no other decision.
- With several replicas an address has the budget on each. The table's budget can be shared; this one is not,
  for the reason in option C.
- A shop with more guests on one address than the budget foresees sees `429` until the deployer raises it.
- Past the 50,000 addresses of decision 4 the budget holds only those already counted. It gives way towards
  the guest.
- The reverse proxy in front of the guest host may keep the same address in its access log for longer. That
  log is outside this record and is for the same data protection contact.
- The privacy notice shown to guests should say that their address is used for a minute to keep the service
  available. Its wording and its legal basis are for the deployer's data protection contact.
