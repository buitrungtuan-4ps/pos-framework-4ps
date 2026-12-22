# ADR-0287 — Integrators read a reference page, and their keys name a partner, limit its networks and rotate with an overlap

**Status** Accepted 2026-12-22 under the owner's request of Phase 10 (2026-12-22); a security change,
so a human reviewer approves it before merge (AGENTS.md §6, owner rule Q5) · **Owner**
@maintainers-security · **Date** 2026-12-22 · Extends [ADR-0037](0037-api-keys.md),
[ADR-0032](0032-webhooks.md) and [ADR-0177](0177-openapi-is-the-route-map.md) · Follows
[ADR-0280](0280-every-key-belongs-to-the-deployment-that-generated-it.md) · Relates to
[ADR-0083](0083-integration-doctrine.md), [ADR-0216](0216-integrations-come-in-three-tiers-and-functions-wait.md)

## Context

The owner asked (2026-12-22) whether a deployed cloud gives other parties an API reference, a way to
issue them keys, and a way to allow-list them. What exists today:

- **Reference.** `GET /v1/openapi.json` is generated from the handlers (ADR-0019, ADR-0177) and is
  public. It is JSON only: a partner needs a tool to read it. The public surface is two routes,
  `POST`/`GET /v1/orders` (`place_orders`) and `GET /v1/stores/{store_id}/rollups/daily`
  (`read_rollups`), plus outbound webhooks (ADR-0032), whose signature check is code, not prose.
- **Keys.** `POST`/`GET`/`DELETE /admin/api-keys` and the console's API keys screen issue, list and
  revoke `pos_<id>_<secret>` keys: tenant-bound, optionally store-bound, scoped, optionally
  expiring, shown once, stored as SHA-256 (ADR-0037), audited, under `console.apikeys.manage`
  (Owner, Admin). A key does not say which partner holds it. Rotation is "issue new, revoke old"
  by hand, so a partner either has a gap or two unrelated keys nobody connects.
- **Allow-lists.** Nothing limits where a key may be used from. Webhook destinations are vetted
  against an SSRF blocklist; ADR-0032 left an optional allow-list "to layer on later". The cloud
  sends no CORS headers. `/v1/orders` is rate-limited per tenant from `cloud.toml`.
- **Connectors in.** Vendor webhooks (`/connectors/*`, ADR-0083, ADR-0283) are signed per vendor
  and throttled; they are not a partner API and stay as they are.

## Options considered

1. **Add an API gateway product or an OAuth server** (Kong, Keycloak). A new service and its keys,
   for two routes. Rejected (ADR-0007, ADR-0280).
2. **OAuth 2 client credentials inside `pos_cloud`.** A token endpoint, short tokens, refresh. It
   gives no control a scoped, expiring, rotatable, network-limited key lacks, and no partner has
   asked for it. Rejected for now; see decision 6.
3. **Extend the existing key and webhook records** (chosen): a reference page from the document we
   already generate, two fields on a key, one rotate action, one list in `cloud.toml`.

## Decision

1. **`GET /v1/docs`** answers an HTML page rendered on the server from the same document as
   `/v1/openapi.json`: each operation with its parameters, scope, request body and status codes; the
   bearer format; and how to verify a webhook (`HMAC-SHA256` over `"{timestamp}.{body}"`, the
   five-minute window, `pos-delivery-id`). No script, no CDN, no new dependency; public like the
   JSON, and it carries no tenant data. The public partner API is exactly what `/v1/openapi.json`
   publishes. `/admin/*` (console) and `/sync/*` (store servers) are not partner APIs.
2. **A key names its partner and may name its networks.** `api_keys` gains `label` (1–80
   characters, the organisation or system the key is for; never a person's name or contact; never
   logged) and `allowed_networks` (at most 32 CIDR blocks, IPv4 or IPv6; empty means any address).
   The migration is additive: existing keys keep no label and any address. The issue request and
   the listing gain both fields; the console requires a label on a new key.
3. **One guard checks the networks.** A layer on the cloud router looks at requests that present an
   API key (`pos_`; a store's device credential `posdev_` is not affected). It verifies the key
   exactly as `authenticate` does. Only a **valid** key with a non-empty list, called from an
   address outside it, is refused: `403 API_KEY_NETWORK_REFUSED`. An invalid key passes on to the
   handler's usual identical `401`, so the guard tells a caller nothing it could not learn with
   the secret. The address is the trusted tail of `X-Forwarded-For` (`trusted_proxy_hops`), the
   same rule the sign-in throttle uses; no address with a non-empty list is refused (fail closed).
   Cost: one more indexed lookup per keyed request, accepted for partner traffic; moving the check
   into `authenticate` would touch about fifteen call sites for the same result.
4. **Rotate with an overlap.** `POST /admin/api-keys/{id}/rotate` with `overlap_hours` (0–168,
   default 24) issues a new key with the same tenant, store, scopes, label and networks, returns
   its token **once**, and sets the old key's expiry to now plus the overlap, or keeps an earlier
   expiry. A revoked or expired key is not rotated (`409`). Audited as `api_key.rotate` with both
   ids and the overlap, never a token. No new permission: `console.apikeys.manage`.
5. **Webhook destinations can be allow-listed.** `webhook_allowed_hosts` in `cloud.toml` lists host
   names; `*.example.com` matches subdomains of `example.com` only. Empty (the default) keeps
   today's rule: any public host. When set, registration refuses another host
   (`400 WEBHOOK_HOST_NOT_ALLOWED`) and the dispatcher skips an endpoint whose host is no longer
   listed, as it skips a URL that became unsafe. The SSRF rules stay first: the list narrows, it
   never widens.
6. **Deliberately not built, with the reason recorded:**
   - **OAuth 2.** Revisit when a partner's platform can only speak it; it would then mint short
     tokens backed by these same key records.
   - **CORS.** The cloud keeps sending no CORS headers, so a browser on another origin cannot call
     `/v1`. A key in a browser is a published key; a browser integration calls its own server.
   - **Per-key rate limits.** `/v1/orders` keeps its per-tenant limit from `cloud.toml`. A per-key
     budget follows when two partners share one tenant.
   - **Last-used time per key.** Follows with a write throttled to once an hour per key.
7. **ADR-0280 holds.** Keys are minted by the deployment's own random source, shown once, stored
   only as SHA-256, and rotated or revoked by the deployer. The inventory row K17 gains "rotate with
   an overlap". Nothing vendor-held is involved.
8. **Console.** The API keys screen gains the label, the networks, a Rotate action that shows the
   new token once, and a link to `/v1/docs`. The Webhooks screen names a refused host. Strings in
   en, vi and ja.

## Consequences

- A partner reads the reference in a browser at `https://<cloud>/v1/docs` with no tooling.
- The Owner sees which partner holds which key, can pin a partner to its addresses, and rotates a
  partner's key without a gap.
- A deployment can restrict where its data is pushed with one line in `cloud.toml`.
- Two published shapes grow additively (`/admin/api-keys` request and listing; `cloud.toml`).
  No port, `pos-proto` type, event or permission changes.
- A key pinned to networks breaks if the partner moves address without saying so; the refusal is a
  distinct `403` so the partner can tell it from a bad key.
