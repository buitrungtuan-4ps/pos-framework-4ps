# ADR-0270 — Each integration shows its health and can be tested

**Status** Accepted 2026-12-09 under the owner's approval of UX Phase 4 · **Owner** @maintainers-architecture ·
**Date** 2026-12-09 · UX Phase 4 ("Sẵn sàng đa quốc gia") · Extends
[ADR-0153](0153-a-vendor-is-a-provider-the-cloud-chooses.md) · Relates to
[ADR-0083](0083-integration-doctrine.md), [ADR-0038](0038-webhook-tls-sender.md),
[ADR-0179](0179-cells-the-directory-and-the-front-door.md)

## Context

The Integrations screen says whether a connection is **on**, not whether it **works** (ux-global
findings 13 and 14). There is no last run, no last error, no way to try a connection and no log, and
the store's Overview has no tile for it, so a broken e-invoice or delivery connection is found by a
cashier. ADR-0153 decision 3 promised that the console "tests the connection before saving it";
nothing does.

The cloud is where a connection's work happens (ADR-0153 decision 1): it receives a delivery
vendor's webhook, answers the vendor, and calls the internet services on the store's behalf. It
already knows each outcome. It just does not keep it.

## Options considered

1. **Derive health from logs.** The logs carry the connection id and a reason, but a log is not a
   query surface for the console, and it is rotated.
2. **Keep outcomes in memory.** No migration, but they vanish on a restart and differ between two
   cloud instances behind one front door.
3. **A small, bounded table of runs per connection** (chosen).

## Decision

1. **A run is one use of a connection, recorded by the cloud.** Each has a time, a kind and an
   outcome:
   - kinds: `INTEGRATION_RUN_TEST` (the test below) and `INTEGRATION_RUN_WEBHOOK_IN` (a vendor's
     webhook reached its connection). Another use the cloud makes of a connection, such as its
     answer to a delivery vendor, gains its own kind when it starts recording;
   - outcome: `OK` or `ERROR`, and for an error one reason token, such as
     `INTEGRATION_REASON_UNREACHABLE`, `INTEGRATION_REASON_BAD_SIGNATURE` or
     `INTEGRATION_REASON_UNMAPPED_ITEM`. The console words each token. A vendor's body, a setting's
     value, a secret and any personal data are never recorded.
2. **Bounded.** The newest 20 runs of each connection are kept; an insert drops older ones. A
   deleted connection's runs go with it. Migration `0110` adds the table, tenant-scoped under row
   level security like every tenant table.
3. **A connection's health is read, not stored**, by `GET /admin/integrations/health`
   (`tenant_id`), under the console's read permission. The console picks the connections that
   serve a store by their scope, as it already does on the Integrations screen. Per connection:
   - `NOT_CONFIGURED` when it is off, its provider is not in this build, or a required setting or
     secret has no value;
   - otherwise `OK` or `ERROR` by its newest run, or `NOT_RUN` when it has none;
   - with the time of the newest run, of the newest OK run, the newest error's reason, and the runs.
4. **"Thử kết nối" is `POST /admin/integrations/connections/{connection_id}/test`**, under
   `ManageIntegrations` and audited. It checks, in order, and records one run:
   - the connection is on and its provider is in the catalogue;
   - every required setting and secret has a value, and each sealed secret opens under the cloud's
     key. The value is opened and dropped, never returned or logged;
   - where the provider has a URL setting (such as `fields::BASE_URL`), one HTTPS request to it through the
     SSRF-vetted client the webhook sender and the federation use, with no credential and a short
     timeout. Any HTTP answer means reachable; a vet refusal, DNS, TLS or connect failure is
     `INTEGRATION_REASON_UNREACHABLE`. A sandbox provider makes no call.
   The test proves the cloud can reach the vendor with what it holds. It does not sign in, because
   a sign-in differs per vendor and would send a credential to a test; a vendor's adapter may add
   its own check later, in its own crate.
5. **The console** shows a Sức khỏe column (OK, Lỗi, Chưa cấu hình, Chưa chạy), the last run and the
   last error in words, a Thử kết nối button and the short log on each connection, and a tile on
   the store's Overview: "Tích hợp: x/y OK", linking to the Integrations screen.

## Consequences accepted

- One migration, two admin routes and their snapshots, and two run kinds. No event, port,
  `pos-proto` or edge change. The store keeps working offline as today; health is HQ's view.
- A test makes one outbound request per press, to the address the tenant configured, under the
  existing SSRF vet, and at most five tests a minute per connection.
- A run's reason is a token, so a new failure needs a token and its words before it can be shown;
  until then it reads as the generic `INTEGRATION_REASON_FAILED`.
