# ADR-0379 — A guest's network address has a budget beside the table's, and is held only in memory

**Status** Proposed · **Owner** @maintainers-architecture · **Date** 2026-12-29 · Extends
[ADR-0283](0283-the-guest-page-gets-its-own-host-a-kiosk-is-locked-to-its-address-and-vendor-webhooks-are-limited-after-the-signature.md)
decision 3 and [ADR-0317](0317-a-guest-follows-their-order-on-a-bounded-stream-and-the-table-limit-can-be-shared.md)
decision 6 · Relates to [ADR-0035](0035-retention-and-pii-masking.md),
[ADR-0090](0090-tls-postures.md), [ADR-0160](0160-everything-a-store-runs-differently-is-published-configuration.md)

## Context

A guest request is held to its table's budget, which the store sets. That budget can be read only after the
token is verified and the store's configuration is found. Stores' servers, activation and vendor webhooks have
a budget per client address before any of that; the guest routes have none. A guest's address is personal data
of a customer, so how it is held is decided before it is counted.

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
   yet: `address_requests`, 1,200 unless set, and `address_window_secs`, 60 unless set; `address_requests = 0`
   turns it off. All the guests of a restaurant usually share one address: 1,200 a minute is 100 tables that
   each ask every five seconds. **It is a proposal**, to be measured with the load driver before a pilot.
3. **The address** is the one `trusted_proxy_hops` picks, as for the other budgets. An IPv6 address is cut to
   its first 64 bits, which is one household or one shop. Requests with no address share one budget.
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
- The privacy notice shown to guests should say that their address is used for a minute to keep the service
  available. Its wording and its legal basis are for the deployer's data protection contact.
