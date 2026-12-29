# Security review of the overhaul's new surfaces

**Status** Accepted · **Owner** @maintainers-security · **Last reviewed** 2026-11-25
**Classification** T3 Internal — the framework's posture, not a store's data
**Relates to** [`security-review.md`](security-review.md) (the pre-production review this extends) ·
[`gate-register.md`](gate-register.md) (L5, the independent pentest, which this does not replace) ·
[`roadmap-v4.md`](roadmap-v4.md) phase 9

Roadmap v4 phase 9 asks for a security review of every surface phases 1 to 6 added. This is that
review. It follows [`security-review.md`](security-review.md): for each surface it says what the
control is and which file implements it, then lists the findings with a severity and whether each
is fixed or tracked.

**How it was made.** An AI agent made this review on 2026-11-24 at `b283e74d`, by reading the code
and its tests, and by probing the CEL parser with inputs built to overflow it. It is a desk review.
It ran no attack against a deployed system, and it is not the independent pentest that gate **L5**
requires. A person should read the findings before the pilot, and §12 lists what the pentest
should cover.

**Severity.** *Critical*: anyone on the internet can take money, data or control. *High*: an
outsider, or a role that should not, reaches personal data, money or another tenant, or can stop
the fleet. *Medium*: a control holds, but only through one layer, or only through a decision or a
deployment step nobody has made yet. *Low*: a nuisance, a bound that is implicit rather than
explicit, or a defence-in-depth gap. *Info*: no finding; the control is recorded as checked.

## 1. Summary

**No Critical or High finding.** Each new surface fails closed on its credential. Each bounds what
an untrusted caller may send. None puts personal data in an event or a log. The findings are two
Medium and thirteen Low. Each Medium finding needs a person to act, or waits for the hardware of
phase 8:

| # | Surface | Finding | Severity | Status |
|---|---|---|---|---|
| G1 | Guest page | The guest page is served on the console's origin | Medium | Fixed in code (ADR-0283); closed once a deployment sets `GUEST_DOMAIN` (§2) |
| K2 | Kiosk | A kiosk's device token lives in a browser that members of the public touch | Medium | Reduced in phase 8 (ADR-0283: a kiosk is locked to its network address); stays Medium until hardware gate **P13** (§3) |

The Low findings are G2 to G6, K1, K3, K4, V1 to V3, N1 and T1, listed under each surface below. G4, G5, K1,
K3 and K4 are fixed in phase 9, and V1 and V2 in phase 8 (ADR-0283). The others are tracked here.

One dependency finding, **D1**, came from CI's `cargo deny` gate during the review and is fixed (§11).

**Phase 10 added §14 to §18**, on the surfaces phases 7, 8 and 10 added, reviewed the same way on
2026-11-25 at `0b53151b`: one more **Medium**, **C1** (a parked card is confirmed as paid on one
person's word), which needs an ADR amending ADR-0230 and is tracked as an owner decision; and the
Lows E1 (fixed), E2, S1, C2 and I1.

## 2. The guest page `/qr/` and `/v1/qr/*`

**What it is.** A guest scans a printed table code and lands on `/qr/#<table token>`, a static page
compiled into `pos_cloud` (`crates/pos-cloud/src/qr_http/page.rs`, `guest/`). The page reads
`GET /v1/qr/menu` and sends `POST /v1/qr/orders` (`crates/pos-cloud/src/qr_http.rs`,
`qr_http/menu.rs`). [ADR-0224](adr/0224-self-order-is-a-guest-page-and-a-kiosk.md) decisions 1–3.

**The controls, checked:**

- **The token is the credential.** It is `HMAC-SHA256(secret, tenant.store.table)`. The tag is
  checked in constant time with `Mac::verify_slice`, which also refuses a truncated tag
  (`crates/pos-cloud-floor/src/qr.rs`). The table comes from the token and never from the body, so
  a guest cannot name another table. A bad token gets the same answer whatever was wrong with it.
- **The guardrails run before intake, on both routes:** QR ordering's switch (off unless the
  published version turns it on, and then `404`), the store being online, business hours, and a
  per-table sliding window. Menu reads have a counter of their own, so reading the menu never
  spends the order budget.
- **The body is bounded.** An order has 1 to 30 lines, 1 to 99 whole items a line and at most 16
  modifiers a line, and a guest's line may carry no note (`OrderLineRequest::guest_shaped`). The
  menu answer leaves out tax classes, codes and courses.
- **The page.** Every file is served with `default-src 'none'; script-src 'self'; style-src 'self';
  connect-src 'self'; img-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'`,
  plus `no-referrer`, `nosniff` and `X-Frame-Options: DENY`. A test refuses `innerHTML`,
  `outerHTML`, `insertAdjacentHTML`, `eval(` and `document.write` in the script, so a menu name
  can only ever be text. The token travels in the URL fragment, which no request carries. The
  basket's idempotency reference is a `crypto.randomUUID()`.
- **No CORS.** `pos_cloud` sets no `Access-Control-Allow-*` header, so another site's script cannot
  read an answer.

**Findings:**

| # | Finding | Severity | Status |
|---|---|---|---|
| G1 | **The guest page shares the console's origin.** `/qr/` and `/admin/*` are served by one `pos_cloud` behind one host. The console's session cookie is `HttpOnly`, `Secure` and `SameSite=Strict`, so a script cannot read it. But a script running on the same origin can still *send* it: any script-injection bug in the guest page would be a console session for any admin who opens a guest link in the same browser. The strict CSP and the no-markup test make such a bug unlikely, which is why this is Medium and not High. It is one layer, though, on a page any stranger can open | Medium | **Fixed in code in phase 8; closed per deployment** ([ADR-0283](adr/0283-the-guest-page-gets-its-own-host-a-kiosk-is-locked-to-its-address-and-vendor-webhooks-are-limited-after-the-signature.md) decision 1): with `GUEST_DOMAIN` set, `guest_host` serves only `/qr/*`, `/v1/qr/*` and `/health` on its own host, `/qr/` on the console's host is `308` to it (printed codes keep working), the console prints new codes with it, and a non-GET `/admin` request from the guest origin is refused `403` (the two hosts are one site, so `SameSite=Strict` alone would not stop a body-less POST). A deployment that has not set `GUEST_DOMAIN` still has this finding; the runbook asks for it before a pilot |
| G2 | **A table token never expires, and one secret signs them all.** A leaked photo of a table's code lets anyone, anywhere, send orders to that table within the guardrails, until the secret changes and every code is reprinted. [ADR-0057](adr/0057-qr-ordering.md) accepted this. It is bounded by staff confirmation, which is on by default, and by the per-table rate limit and business hours. A store that turns staff confirmation off sends such an order straight to the kitchen | Low | Tracked: a per-store secret with a key id, so one store's codes can be rotated alone. Keep staff confirmation on for the pilot |
| G3 | **The menu's limit is the order limit.** Menu reads use `per_table_limit` (by default 10 a minute) on their own counter. A table of guests who each open and reload the page can be refused a menu. Anyone holding the code can also use up one table's menu and order budget, which locks out only that table | Low | Fixed ([ADR-0316](adr/0316-the-guest-menu-knows-what-the-till-ran-out-of-and-is-revalidated-not-rebuilt.md) decision 5): menu reads count against `qr.guest_reads_per_window` (default 120), a published setting |
| G4 | **The idempotency key does not include the table.** Intake is idempotent on `(tenant, store, channel, external_reference)` (`crates/pos-cloud/src/relay.rs`). A guest who sent another table's reference would get that order's id and total back, and their own lines would be dropped. The page mints the reference with `crypto.randomUUID()`, so the reference cannot be guessed | Low | **Fixed in phase 9** (#1352): `POST /v1/qr/orders` puts the token's table and a `:` in front of the guest's reference |
| G5 | **The per-table counters never forgot a table.** `TableRateLimiter` kept an empty entry for every table that had ever been counted. Only a validly signed token reaches it, so the map's size was bounded by the number of printed tables, not by an attacker. Still, `AGENTS.md` asks every in-memory structure for an explicit limit | Low | **Fixed in phase 9** (#1343): an entry is dropped once its window is empty, and the map has a stated ceiling |
| G6 | **The menu read carries the token in its query string,** so a reverse proxy's access log records it. `pos_cloud`'s own trace records only the path. The token is printed on the table, so this discloses nothing that is not already on display | Low | Tracked, and narrower than it reads: the shipped Caddy configuration (`deploy/Caddyfile.d/`) writes no access log, so this applies only to an operator's own proxy. Turn off query logging there, or move the token to a header in a later API version |

## 3. The kiosk session, its scope and `/ws`

**What it is.** A till on a terminal the console made `DEVICE_CLASS_KIOSK` signs in as that
terminal's own staff record with `POST /api/session/kiosk`, with no PIN
(`crates/pos-edge/src/http/kiosk.rs`). [ADR-0224](adr/0224-self-order-is-a-guest-page-and-a-kiosk.md)
decision 4.

**The controls, checked:**

- **Sign-in.** Only a paired device that is bound to a terminal the signed `devices` node names
  `DEVICE_CLASS_KIOSK` may sign in. A binding that cannot be read is refused. Binding a device
  needs `admin.device.manage`. The kiosk's record is derived on the edge from the signed node, and
  a code-and-PIN sign-in as `KIOSK-…` is refused (tests in `crates/pos-edge/tests/kiosk.rs`).
- **Grants.** The fixed set `{sales.line.add, billing.bill.open}`
  (`pos_core::permission::KIOSK_GRANTS`) replaces whatever the package publishes for that record.
  Payment, drawer, discount, comp and reprice are refused, and tests show each refusal.
- **Scope.** `kiosk_gate` (`crates/pos-edge/src/http/kiosk_scope.rs`) is an allow-list of twelve
  routes. Each route that names an order or a line passes only if the kiosk opened that order. Any
  other route, a trailing slash or an unparsable id is refused `403 KIOSK_NOT_ALLOWED`. A test
  checks every listed route against `docs/snapshots/routes.txt`.
- **Leaving.** Leaving the kiosk is a person's ordinary PIN sign-in, with its lockout, and it needs
  `admin.kiosk.exit`. Otherwise the answer is `403 KIOSK_EXIT_NOT_ALLOWED`.
- **`/ws`.** A kiosk-bound device is refused the store's event stream (`http/ws.rs`).

**Findings:**

| # | Finding | Severity | Status |
|---|---|---|---|
| K1 | **`/ws` failed open when the binding could not be read.** The sign-in refuses a device whose binding read fails. `/ws`, though, treated a read failure as "not a kiosk" and opened the whole stream | Low (a read failure on the store's own database, from a device already paired) | **Fixed in phase 9** (#1347): `/ws` answers `503` when the binding cannot be read, on a store that has a kiosk terminal |
| K2 | **The kiosk's device token lives in a public browser.** Anyone who can open the kiosk browser's developer tools or storage can carry the token to another machine on the store's network. With it they reach the kiosk's own scope, `GET /api/pair/devices` (the paired devices' names), and code-and-PIN sign-in attempts, which the per-person lockout limits. They do not reach money, other orders or `/ws` | Medium | **Reduced in phase 8** ([ADR-0283](adr/0283-the-guest-page-gets-its-own-host-a-kiosk-is-locked-to-its-address-and-vendor-webhooks-are-limited-after-the-signature.md) decision 2): the store server locks a kiosk-bound device to the address of its first kiosk request since start or since it was bound, and refuses the kiosk's sign-in and its record's requests from any other address `403 KIOSK_DEVICE_MOVED`; binding again releases it, and a person's code-and-PIN sign-in is not locked. A copied token now needs the kiosk's own address too. Still tracked: phase 8's kiosk lockdown on Windows ([ADR-0201](adr/0201-the-till-runs-on-every-device-class.md)), proved on the NUC by hardware gate **P13**; `GET /api/pair/devices` is not locked. A kiosk that has been tampered with is unpaired from the console |
| K3 | **A kiosk may open an order on any channel, or as a tab.** `POST /api/orders` is on the kiosk's list with its whole body: `channel` and `tab`. The till sends only the store's accepted channels. A tampered kiosk could open a tab, or an order on another channel, which changes that order's tax. It still cannot take payment, so a person sees the order | Low | **Fixed in phase 9** (#1351): a kiosk's `POST /api/orders` is refused `403 KIOSK_NOT_ALLOWED` for a tab or for a channel other than eat-in or takeaway |
| K4 | **Leaving a kiosk lets a person through when the binding cannot be read.** A person's PIN sign-in on a kiosk asks whether the device is a kiosk, to require `admin.kiosk.exit`. If the binding read fails, the sign-in goes on as on an ordinary till. Only a person with a valid PIN and an unexpired lockout budget gets this far, and only while the store's own database is failing | Low | **Fixed in phase 9** (#1353): the sign-in is refused `503` on a store that has a kiosk terminal, as `/ws` is since K1 |

## 4. The cloud gateway (ADR-0198)

**What it is.** `POST /sync/stores/{store_id}/gateway/calls`, through which a store's external
lookup goes (`crates/pos-cloud/src/gateway/`, `outbound.rs`).

**Checked; no finding.**

- **Credential.** The store's device credential or store key, with `call_gateway`, and bound to
  the store in the path (`require_store`). The endpoint must be the credential's tenant's and
  enabled, and the answer is one `404` otherwise.
- **SSRF.** Before every attempt `vet` refuses anything but `https`, credentials in the URL, and any
  address in the loopback, private, link-local, CGN, benchmarking, documentation, reserved or
  multicast ranges. It checks IPv4-mapped IPv6 and NAT64 too (`webhook/ssrf.rs`, with its tests).
  The dial goes only to the addresses vetted, with TLS verified against the hostname, so DNS
  rebinding has no window. No redirect is followed, and the answer is capped at 256 KiB.
- **Values.** A store's values are checked against the endpoint's declared fields, at most 1,024
  characters each, and put into the query by `url::Url::query_pairs_mut`, never by string
  concatenation. Only declared answer fields come back.
- **Budgets and retries.** There is a per-store and a per-endpoint rate limit, a circuit breaker
  per tenant, and at most two retries, only for an endpoint declared idempotent.
- **Secrets.** Header secrets are sealed under the tenant's versioned key
  ([ADR-0217](adr/0217-secrets-are-sealed-under-versioned-tenant-keys.md)). `OutboundRequest`'s
  `Debug` prints neither a header nor the body, and nothing logs a value.

*Info:* the replay cache is keyed by `(tenant, store, idempotency key)` without the endpoint, so a
store that reuses a key across two endpoints gets the first answer back. It is the store's own
data, so this is not a finding, but it is worth knowing when writing a till act.

## 5. Webhooks and their filters

**Checked; no finding.** A tenant's webhook URL is vetted when it is saved, and again before each
batch is delivered. The transport dials only the vetted addresses (`webhook/transport.rs`). Each
delivery is HMAC-signed, has a stable `pos-delivery-id`, and is stopped by a circuit breaker on a
dead endpoint. The event-type filter (`WebhookEndpoint::sends`) chooses which events are sent. An
empty filter sends all of them, as before. The payload is the event log, which holds no personal
data by construction (`crates/pos-proto/src/pii.rs`).

## 6. Delivery-vendor intake and the public API

**What it is.** `POST /connectors/{tenant_id}/{connection_id}/orders` (`crates/pos-cloud/src/connectors/route.rs`)
and `POST /v1/orders` (`orders.rs`). [ADR-0215](adr/0215-a-delivery-order-names-its-vendor.md).

**The controls, checked:** the connection must be enabled, store-scoped and of a known provider,
and the answer is one `404` otherwise. The body is at most 64 KiB, and each connection may send 20
a second. The vendor's signature is checked over the raw body in constant time, before the body is
parsed. A recipient is kept apart as a subject record under the store's retention, and the order
carries only its `subject_id`. The store reads the recipient back through `GET /sync/stores/{store_id}/subjects/{subject_id}`, which needs `relay_orders`, binds the credential to the store in the path, and finds a record only under that store (`fetch_for_store`), so one store cannot read another's recipient even though a subject id is derived from the order's key and time. A refusal logs the connection id and the reason, never the body. On
`/v1/orders` the key's scope is checked, the store is bound to the key's tenant (an unknown store
and another tenant's store get the same `404`), and each tenant has a budget.

| # | Finding | Severity | Status |
|---|---|---|---|
| V1 | **The per-connection limit is charged before the signature is checked.** That is the right order for a limiter. But anyone who knows a connection's URL can spend its 20 a second and delay the real vendor's orders | Low | **Fixed in phase 8** ([ADR-0283](adr/0283-the-guest-page-gets-its-own-host-a-kiosk-is-locked-to-its-address-and-vendor-webhooks-are-limited-after-the-signature.md) decision 3): `/connectors/*` is throttled per client address (100 a second) before the signature, in the pre-authentication layer, and the connection's 20 a second is charged only after the signature verifies |
| V2 | **The demo connector signs the body alone, with no timestamp.** A captured webhook can be replayed. Intake is idempotent on the vendor's reference, so a replay creates nothing | Low | **Fixed in phase 8** ([ADR-0283](adr/0283-the-guest-page-gets-its-own-host-a-kiosk-is-locked-to-its-address-and-vendor-webhooks-are-limited-after-the-signature.md) decision 4): the demo connector signs `<x-demo-timestamp>.<body>` and refuses a timestamp more than 300 seconds off; a body-only signature is accepted only while the order's signed `placed_at_ms` is within 24 hours. `OrderConnector::verify` is handed the clock, and the adapter guide's checklist asks every connector to check its vendor's timestamp or nonce |
| V3 | **The recipient rests in the cell.** Name, phone and address are kept in the cell's `subjects` table, so they cross a border whenever the cell runs outside the store's country. For Vietnam the owner decided on 2026-10-14 that the cell is hosted in Vietnam (gate **L6**), so this holds only if the pilot's cell is actually deployed there. For Japan and India it is the open B10.4 decision | Low | Tracked: deploy the pilot's cell in Vietnam; B10.4 ([`data-residency.md`](data-residency.md#b104-the-decision-the-owner-owes)) and gate **L3** for the other countries |

## 7. The package push and the NATS wake (ADR-0195)

**The controls, checked:** a wake carries only a `config_version_id`, and the store then pulls
over the authenticated `/sync` rail it already uses. The pull's tenant check and last-known-good
apply stay the only way configuration reaches a store. Wake-driven pulls run at most one at a time
and at most one a second, so a flood of wakes costs one `up_to_date` answer a second. Every CEL
condition in a package is compiled under §8's limits before the version is applied.

| # | Finding | Severity | Status |
|---|---|---|---|
| N1 | **One fleet token on the bus.** Until per-store mTLS ([ADR-0089](adr/0089-edge-event-bus-transport.md)), any box can subscribe to every store's wake subject, which shows when a store publishes, and can forge a wake, which costs that store one pull | Low | Open until the security maintainers close it. Changed by [ADR-0376](adr/0376-the-configuration-wake-travels-on-the-order-request-a-store-holds-open.md): the wake no longer travels on the bus. A store hears it on its own order request, under a credential that reaches only its own store |

## 8. CEL evaluation limits (ADR-0193, ADR-0202)

**Checked; no finding.** `pos_rules::Rules::compile` refuses anything over 1,024 characters before
it parses. It then counts bracket depth in the text, outside string literals, and refuses anything
deeper than 32 before the parser recurses. This matters because the unoptimised parser overflows a
2 MiB stack at about 16 brackets, and an overflow aborts the process. After parsing, a walk refuses
more than 256 nodes, a depth over 32, the five loop macros, any function outside the 21 allowed,
`double`, struct literals and unknown variables. A panic inside the evaluator is caught and becomes
`RuleError::Panicked`.

This review also probed nesting that uses no bracket, on the default 2 MiB test stack:
1,000 `!` in a row, 1,000 unary minus signs, 70 nested ternaries, 120 chained `||` and 400 member
selections. Each was refused or compiled without overflowing. Those probes are now regression
tests in `crates/pos-rules/src/tests.rs`.

## 9. Custom data: keeping personal values apart (ADR-0194, ADR-0206)

**Checked; no finding.** A field declared personal is stored in the edge's `subjects` table and
never in an event, a log or the cloud. Each value expires on its field's own period. Reading one
needs `data.personal.read`. An erasure travels on the `erasures` node, and the store confirms it
with an event that carries only the id. `crates/pos-edge/tests/personal_values.rs` proves that a
personal value reaches no event and no log. Gate **L8** (full-disk encryption on a box that holds
personal values) stays a human gate.

## 10. A bar tab's guest label (ADR-0221)

**Checked.** The label is off by default (`tabs.guest_label`), at most 32 characters with no
control characters, and kept in the edge's subject store under the order. It is masked when its
retention ends, and never written to an event, a log, a ticket or the cloud
(`crates/pos-edge/tests/tab_label.rs`). Writing one needs `sales.line.add`. A kiosk cannot reach
it, because the route is not on its list.

| # | Finding | Severity | Status |
|---|---|---|---|
| T1 | **Any signed-in person on any till reads every open tab's label** in `GET /api/tabs`. That is the purpose of the label, which is to find a tab again. It does mean that the store's DPIA entry covers every member of staff as a reader | Low | Tracked: the DPIA note in [`data-residency.md`](data-residency.md#a-bar-tabs-guest-label-dpia-note) says so; no code change |

## 11. Dependencies

`cargo deny check advisories` runs on every pull request and nightly
([`security-review.md`](security-review.md) §6). During this review it went red on every open pull
request:

| # | Finding | Severity | Status |
|---|---|---|---|
| D1 | **`url` 2.5.8 has a RustSec advisory, RUSTSEC-2026-0592.** The `url` crate parses every address the gateway and webhook SSRF vet checks (`webhook/ssrf.rs`, §4 and §5), and the gateway's query building. Its severity is the one the advisory gives; this review did not assess it further | As the advisory rates it | **Fixed in #1344**, which moves `Cargo.lock` to `url` 2.5.9 |

The gate did its job: no change merged while the advisory was open.

## 14. The cloud's e-invoice submission and corrections (ADR-0225, ADR-0241)

**Checked.** The submitter reads each store's log as the trusted role, as the projector does, and
keeps each invoice's state in `einvoice_submissions` under row-level security by tenant. A row holds
the buyer's `subject_id` and nothing personal; nothing is submitted but the store's own number, the
date and the total until a vendor's field set is chosen. The list (`GET /admin/einvoices`) needs
`console.data.read` and names no buyer. A correction needs `console.einvoices.correct` (OWNER, ADMIN),
is audited as `einvoice.correct`, and takes its number under a correction symbol no store holds, with
a number unique per tenant (migration 0107). A provider's refusal text is shown in the console as
text, never as markup. Only `einvoice.sandbox` serves, so nothing reaches a tax authority.

| # | Finding | Severity | Status |
|---|---|---|---|
| E1 | **A correction of nothing, or a replacement below zero, was accepted**, taking a number from the correction symbol for no change or invoicing a negative sale | Low | **Fixed in phase 10**: refused `400 OUT_OF_RANGE` on `total_minor` (`crates/pos-cloud/tests/cloud/einvoices.rs`). The phase-10 demo found an adjustment could still take an invoice below zero; that is refused too, counting every earlier correction |
| E2 | **`POS_DEMO_EINVOICE` scripts the sandbox** to refuse or time out. It reaches only the sandbox, which is the only provider; once a vendor is built the variable must not reach it | Low | Tracked: the vendor adapter's review |

## 15. The e-invoice symbol and its allocation (ADR-0240)

**Checked.** Setting and allocating a symbol needs `console.config.publish`, and both are audited
with the symbol. The ledger refuses a symbol another store of the tenant holds
(`409 E_INVOICE_SYMBOL_IN_USE`) and never forgets one. The unauthenticated `/activate` allocates only
after a valid, single-use code is spent, so a stranger cannot exhaust a tenant's 676 symbols; a
failed allocation never fails the activation.

| # | Finding | Severity | Status |
|---|---|---|---|
| S1 | **Ops may set a store's legal symbol**, because the routes reuse `console.config.publish`, which Ops holds. The ledger stops a collision and the trail names who did it | Low | Tracked: an owner who wants it narrower asks for a permission of its own |

## 16. The card through the terminal, its park and resolve (ADR-0230)

**Checked.** `POST /api/bills/{id}/card` and `.../resolve` need `billing.payment.take` and a signed-in
person. The edge mints the payment's id before it asks the terminal, so a retry cannot charge twice.
An unknown result parks the bill, across a restart. A kiosk reaches the card route for the whole of
its own bill only, with no tip (`ui/tests/kiosk.spec.mjs`). `billing.payment.captured` gains
`terminal_reference`, the fake terminal's reference.

| # | Finding | Severity | Status |
|---|---|---|---|
| C1 | **`CONFIRM` records a parked card as captured on one person's word.** Anyone who may take payment can turn an unknown card into a paid bill without the terminal agreeing; a cashier who took cash could settle the bill this way and keep the cash. ADR-0230 decision 3 chose this on purpose, for a terminal that answers nothing while its slip says approved | **Medium** | **Tracked: owner decision.** Changing it needs an ADR amending ADR-0230. The recommended option is a manager's badge and PIN on `CONFIRM`, as a void needs, and a line for hand-confirmed cards on the drawer's close. Until then, a store's manager reviews hand-confirmed cards against the terminal's batch each day |
| C2 | **`terminal_reference` travels in an event to the cloud.** The fake's is an opaque id; a real vendor's could carry a masked card number or an authorisation code | Low | Tracked: B10.3's adapter must pass only an opaque reference, checked in its review |

## 17. The edge's container image (Program C, #1356)

**Checked.** The image wraps the released binary rather than building one, runs as uid 10002 and not
as root, keeps its state in one volume, and exposes one port.

| # | Finding | Severity | Status |
|---|---|---|---|
| I1 | **The base image `debian:trixie-slim` is named by tag, not digest**, so a rebuild may take a different base | Low | **Closed**: pinned by digest in `deploy/edge-image/Dockerfile`; Dependabot's `docker` entry proposes the next digest weekly |

## 18. POS Station's kiosk mode (ADR-0201 decision 2, #1357)

**Checked** in code: full screen, frameless, on top, not closable and without Quit. Not verified on
a NUC; finding **K2** (§3) and hardware gate **P13** cover leaving it. A crash watchdog and a native
PIN exit are not built.

## 12. What the pentest (gate L5) should add to its scope

These go on top of [`security-review.md`](security-review.md) §9:

1. **The guest page.** Try to inject script through every menu field the console lets HQ write. Try
   to replay a table's token on another store. Try to walk the guardrails rather than the
   signature. If G1 is still open, show what a script on `/qr/` can do on `/admin`.
2. **The kiosk.** With a kiosk's device token, try each route outside the allow-list, each order
   the kiosk did not open, `/ws`, and leaving the kiosk without `admin.kiosk.exit`.
3. **The gateway and webhooks.** Try SSRF through every way of writing an address: decimal, octal,
   IPv6 zone ids, NAT64, a redirect, and DNS that answers differently on its second lookup.
4. **Connector intake.** Try forged signatures, oversized bodies and a connection of another
   tenant.
5. **Phase 7 to 10's surfaces.** With an Ops session, try the symbol routes against another tenant's
   store; with a cashier's session, try to resolve another bill's parked card and to settle by
   `CONFIRM` (C1); try `/activate` with a spent code to see that no symbol is allocated.

## 13. Keeping this page honest

A finding moves to *Fixed* only with the pull request that fixes it and the test that holds it. A
new surface after phase 9 adds a section here, or its own review that this page links to.
