# ADR-0293 — Each API key has its own rate limit, under its tenant's

**Status** Accepted 2026-12-23 on the owner's written approval of the pull request (Phase 11, GAPS-AW §4.6); a security
change, approved by a human before merge (AGENTS.md §6) · **Owner**
@maintainers-security · **Date** 2026-12-23 · Extends
[ADR-0037](0037-api-keys.md), [ADR-0056](0056-public-order-intake.md) and
[ADR-0287](0287-integrators-read-a-reference-page-and-their-keys-name-a-partner-limit-its-networks-and-rotate-with-an-overlap.md)
· Relates to [ADR-0067](0067-multi-admin-console-rbac.md) (the sliding-window limiter), ADR-0294 (an API key as
a service account; proposed)

## Context

The public API has two routes for partners: `POST`/`GET /v1/orders` and
`GET /v1/stores/{store_id}/rollups/daily`. Today:

- `/v1/orders` is limited **per tenant** (`orders_max_requests` = 300 per `orders_window_secs` = 60
  in `cloud.toml`), so two partners of one tenant share one budget and one partner's loop starves
  the other.
- `/v1/stores/{id}/rollups/daily` has **no limit**.
- A key names its partner and is pinned to networks (ADR-0287), but carries no limit of its own.
- The limiter (`SlidingRateLimiter`) is in-process, keyed by strings, one limit for every key; a
  refusal is `429` with `Retry-After`. It sweeps expired keys past 4,096 tracked keys but has no
  hard cap.

## Options considered

| Option | Pros | Cons |
|---|---|---|
| A. Keep the per-tenant limit, add one to rollups | One config line | Partners of a tenant still share a budget |
| B. **Per key, under the tenant's: a nullable limit on the key, the deployment default otherwise; both checked on every `/v1` call** | Fair between partners; covers reads; reuses the limiter, which already checks several keys at once; config-driven | A migration, a console field, a small limiter change |
| C. Limit in Caddy | No code | Not per key (Caddy cannot read the key's record); a plugin |
| D. A shared limiter in NATS KV or Redis | Survives restarts and several replicas | New infrastructure (its own ADR); the cloud is one box today |

Option **B**.

## Decision

1. **Every `/v1` route is limited, by key and by tenant.** After authentication, the call counts
   against `key:<api_key_id>` with the key's limit and `tenant:<tenant_id>` with the tenant's, in one
   check; it is refused if either is full. The device-credential `/sync` limit (per connection,
   before authentication) is unchanged.
2. **Limits are configuration, never code.** In `cloud.toml`, with defaults and documented in
   `docs/configuration.md`:
   - `api_key_requests_per_minute` (default 120): a key's limit when it names none;
   - `api_tenant_requests_per_minute` (default 300; `orders_max_requests` and `orders_window_secs`
     stay accepted as its old spelling and win when set, so no deployment changes);
   - `api_rate_limit_max_tracked_keys` (default 4,096).

   An API key gains an optional `rate_limit_per_minute` (1 to 6,000), set when the key is issued or
   later, by whoever holds `console.apikeys.manage`, audited as `apikey.rate_limit.set`; absent
   means the default. Migration 0117 adds the nullable column; the console's API keys screen shows
   and edits it.
3. **Bounded memory.** The limiter's map holds at most `api_rate_limit_max_tracked_keys` keys: past
   that it first drops keys whose window is empty; if it is still full, the call is let through
   untracked and counted in a metric (`pos_cloud_rate_limit_untracked_total`), which fails open as a
   restart already does. Each key's deque is bounded by its own limit. The limiter takes a limit per
   presented key (an additive method beside `check_and_record`).
4. **The refusal.** `429` with `Retry-After` in whole seconds (never below 1) and the AIP-193 body
   `RESOURCE_EXHAUSTED` with one detail, `{ "field": "api_key" | "tenant", "reason":
   "RATE_LIMITED" }`, saying which budget is full, without naming a partner or a person. The
   OpenAPI document lists the `429` on every `/v1` operation; the integration guide says how to back
   off.
5. **State stays in-process.** The cloud is one box (P8); a restart clears the windows and fails
   open. A shared limiter waits for a second replica and its own record (option D).

## Consequences accepted

- Additive: a nullable column, optional config keys with defaults, an additive request field on
  key issue and update, a `429` newly documented on the rollups route. No wire-protocol or
  `pos-proto` change; no port change.
- A partner that reads rollups in a tight loop starts receiving `429`s at 120 a minute; the
  upgrade note says so.
- The per-tenant figure keeps its meaning; only its scope widens from `/v1/orders` to every `/v1`
  route.
