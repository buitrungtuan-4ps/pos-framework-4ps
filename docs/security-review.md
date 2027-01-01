# Pre-production security review

**Status** Accepted · **Owner** @maintainers-security · **Last reviewed** 2026-09-05
**Classification** T3 Internal — the fork-neutral posture, not a store's data

The review production-readiness **S6** asked for, and the document gate **L5** (an independent
pentest) is sequenced after. It states what the system's security posture *is*, surface by surface,
with the file that implements each claim; then it lists what is still open, and what a pentest should
actually spend its time on.

Scope is the **Vietnam pilot**: the cloud tier as `deploy/compose.yml` runs it, the store server
(`pos_edge`), the two browser front-ends, and the rails between them. JP and IN are out of scope —
their go-live is gated on registrations that do not exist yet (gate register **X1**/**X2**).

Roadmap v4's new surfaces (the guest page, the kiosk, the gateway, delivery intake and the rest) are reviewed in [`security-review-overhaul.md`](security-review-overhaul.md). Two earlier notes stay valid and are not repeated here: [`security-review-ws-d.md`](security-review-ws-d.md)
(the ops-hardening pass) and the per-phase reviews recorded in the ADRs it cites.

---

## 1. The tiers, and what an attacker reaches from where

Three trust zones, deliberately not four:

| Zone | What runs there | Reachable from |
| --- | --- | --- |
| **Cloud** | `pos_cloud`, PostgreSQL, NATS JetStream, Garage, the console SPA | The public internet, through a reverse proxy that terminates TLS ([ADR-0044](adr/0044-fork-and-deploy.md), [ADR-0090](adr/0090-tls-postures.md)) |
| **Store LAN** | `pos_edge`, its SQLite database, the till/KDS browsers, printers | Anyone on the shop's network |
| **Device** | A paired browser holding a device token | The person holding the tablet |

The store never accepts an inbound connection from the cloud. Every cloud→store flow is a store-initiated
pull: config (`GET /sync/stores/{id}/config`), the order relay's long-poll, the heartbeat, the OTA
fetch. That is an architectural property ([ADR-0001](adr/0001-offline-first-store-autonomy.md),
[ADR-0061](adr/0061-order-relay.md)), and it is the reason a shop needs no perimeter rule and no
port forward: **there is no cloud-side capability to reach into a store**, so a compromised cloud
cannot address a till directly. It can still publish a config or an OTA plan the store will pull —
see §6.

The one inbound rule a store does need is on the box's *own* firewall, admitting the tills and
kitchen displays on the same LAN to the listen port — which the generated installers add on the
Private profile only, never Public, for exactly the reason above: nothing off that LAN has any
business addressing the till API. See
[`bring-a-store-online.md`](guides/bring-a-store-online.md) §"The listen port".

## 2. Authenticated surfaces

Every route in the tree sits behind exactly one of these gates. There is no unauthenticated write
anywhere except the two bootstrap exchanges, which are single-use by construction.

### Cloud

| Surface | Gate | Where |
| --- | --- | --- |
| `/v1/*` (integrator API) | Bearer API key → tenant + scopes | `auth/apikey.rs`, `auth/bearer.rs` |
| `/sync/*` (store rails) | The same bearer, additionally **bound to one store**; or the box's own device credential, bound to its store with exactly `read_config`, `relay_orders`, `publish_events` and `call_gateway` (the last for its till's lookups, [ADR-0214](adr/0214-a-tills-external-lookup-is-one-catalogue-act.md)), and dead once the device is archived ([ADR-0143](adr/0143-the-device-credential-syncs-and-events-travel-over-https.md)) | `require_store`, production-readiness **S1** |
| `POST /claim`, `POST /claim/{claim_id}/collect` | None: a box with no store opens a claim and collects it with a secret only it holds ([ADR-0148](adr/0148-an-unclaimed-box-shows-a-code-and-the-console-claims-it.md)); binding it needs `console.devices.manage` on `/admin/claims/bind` | `claim.rs` |
| `/admin/*` (console) | Session cookie → admin identity → **per-route permission**, named on each operation of `docs/openapi-admin.json` as `x-permission` and held to the handler's `require_permission` call by a test ([ADR-0177](adr/0177-openapi-is-the-route-map.md)) | `auth/session.rs`, `auth/console_rbac.rs` — 180 `require_permission` call sites |
| `/internal/*` (ingest) | A shared secret in a header, ≥32 chars, refused at boot if short | [ADR-0097](adr/0097-internal-route-authentication.md), `config.rs` |
| `/health` | None, by design — a liveness probe with no data in it | `health.rs` |
| `/ready` | None, by design: whether the database answers, and nothing else. One `SELECT 1` a call | `http/health.rs` |
| `POST /admin/login`, `/admin/setup` | Credential exchange (see below) | `auth/admin.rs` |

### Store server

| Surface | Gate | Where |
| --- | --- | --- |
| `/api/*` domain routes | Paired **device token**, then a **signed-in employee** | `http/auth.rs` (`require_paired_device` → `require_signed_in`) |
| `/ws` | The same device token, over `Sec-WebSocket-Protocol` because a browser cannot set a header on an upgrade | `http/auth.rs` |
| `GET /api/pair/this_device` | Paired device token alone: POS Station's token probe, asked with nobody signed in. It answers for the calling token only and names no other device | `http/pair.rs` |
| `GET /api/pair/devices` | Paired device token alone, while a POS Station older than `this_device` still reads it as its probe ([ADR-0158](adr/0158-the-till-enforces-each-persons-own-permissions.md) decision 8) | `http/pair.rs` |
| `POST /api/pair/codes`, `POST /api/pair/revoke` | Both domain gates, and the signed-in person's own role must grant `admin.device.manage` ([ADR-0158](adr/0158-the-till-enforces-each-persons-own-permissions.md) decision 8) | `http/pair.rs` (`manager_routes`) |
| `GET /api/print/agent`, `POST /api/print/agent`, `POST /api/print/agent/revoke` | Both domain gates, and the signed-in person's own role must grant `admin.device.manage` ([ADR-0112](adr/0112-print-agents.md)). The read lists the store's terminals, each held by this device, another device or none, and never names another device. A terminal the node does not list is named only to the device that holds it | `http/print_agent.rs` |
| `POST /api/pair` | The six-digit pairing code — single-use, five-minute TTL, budgeted (see §3) | `pairing.rs` |
| `POST /api/activate` | The one-time activation code from the setup sheet | [ADR-0050](adr/0050-activation-code-exchange.md) |
| `/healthz` | None | `http/health.rs` |

The two unauthenticated routes are the bootstrap exchanges, and both spend their credential: an
activation code pairs one box and is then dead; a pairing code pairs one device and is removed on
redemption.

## 3. Credentials — what exists, how it is stored, what throttles it

| Credential | Held as | Throttle |
| --- | --- | --- |
| Super-admin password | **Argon2id** with a per-user salt | Sliding-window limiter *before* the verify runs, so guessing costs the attacker a `429`, not the server a hashing storm (`auth/rate_limit.rs`) |
| Super-admin second factor | **Mandatory TOTP**, plus one-time recovery codes | Same limiter; a code is single-use |
| Console session | A 256-bit CSPRNG token; only its **SHA-256** is stored | Sliding idle TTL, listable and revocable by the owner |
| API key | A CSPRNG secret; only its **SHA-256** is stored, shown once | Per-tenant limiter on `/v1/orders`, per-connection on `/sync` |
| Staff PIN | **Argon2id**, 4–8 digits; a tenant may require at least N (`session.pin_min_length`), which the cloud applies when a PIN is set or reset and which leaves a PIN already set working | Per-person attempt lockout at the edge (by default five wrong in a row, five minutes; a store may set 3 to 10 attempts and 1 to 60 minutes, and no value switches it off), counted across sign-in and manager approvals, so an approval prompt is no way round it — the PIN's defence is the cost plus the lockout, never the digit count |
| Device token (till) | A 128-bit CSPRNG value; only its **SHA-256** reaches disk or the process map ([ADR-0091](adr/0091-durable-edge-auth-state.md)) | Retirable per device (**O1**) |
| Activation code | Twelve characters from OS entropy; only its **SHA-256** is stored, single-use ([ADR-0050](adr/0050-activation-code-exchange.md)) | 10 exchanges per client per 10 minutes on `/activate`, checked before the code is looked up. A code for another store is refused unspent, with the same answer as an unknown one |
| Device credential (box) | `posdev_` + a 256-bit CSPRNG secret; only its **SHA-256** is stored, shown once ([ADR-0051](adr/0051-device-credential-provisioning.md)) | Per-connection on `/sync`; archiving the device refuses it ([ADR-0143](adr/0143-the-device-credential-syncs-and-events-travel-over-https.md)) |
| Claim code | Eight characters (40 bits) from OS entropy; only its **SHA-256** is stored; binds once, within an hour, and only from a console session with `console.devices.manage` ([ADR-0148](adr/0148-an-unclaimed-box-shows-a-code-and-the-console-claims-it.md)) | Opening a claim shares `/activate`'s 10 per client per 10 minutes |
| Claim secret | 256 bits from OS entropy, never shown; only its **SHA-256** is stored; collects once | 120 polls per client per 5 minutes on `/claim/{claim_id}/collect`; a wrong secret, an unknown claim and a collected one get the same answer |
| Pairing code | Six digits, five-minute TTL, in memory only | 10 consecutive failures shut the endpoint for 60s, checked *before* the code table is read (**S4**) |
| Store sync key | OS keyring, or a mode-0600 env file — **never** `config.toml` | Scoped to one store (**S1**) |
| Artefact signing key | **Never on a runner or a VPS** — offline custody (gate **H1**/**H3**) | n/a |

A plain SHA-256 is the right primitive for the machine-generated credentials and the wrong one for the
human-chosen ones, and the split above is deliberate: a 128- or 256-bit CSPRNG value has no dictionary
to run and no salt to add, and its lookup sits on the gate every request crosses. A password and a
4-digit PIN both get Argon2id.

**A digest is not a credential here.** The gate hashes what the client presented and compares digests,
so holding a stored digest authenticates nothing — a stolen `pos.db` or a dumped `api_keys` table
yields values that cannot be presented.

## 4. Tenant isolation

Three independent layers, and the cloud does not rely on any one of them:

1. **Row-level security** on 40 tables (`ENABLE ROW LEVEL SECURITY` + a `tenant_id = current_setting('app.tenant_id')` policy in every migration that creates one).
2. **An explicit `WHERE tenant_id = $1`** in every adapter query. The server connects as the trusted pool owner, which *bypasses* RLS — so the filter is the primary control and RLS is the second line, not the reverse. A reader who assumes the RLS policy is what isolates tenants will misread this code.
3. **The cloud stamps the tenant on ingest** ([ADR-0101](adr/0101-the-cloud-stamps-the-tenant.md)): an event's tenant is looked up from the store registry, not believed from the envelope the store sent, so a mistyped or forged claim cannot mis-file another tenant's history.

The console is deliberately **global** (a super-admin sees every tenant) and names its tenant in a
`?tenant_id=` query ([ADR-0060](adr/0060-cloud-back-office-dashboard.md)); isolation there is the
RBAC permission, not the tenant.

## 5. Data classification, and where each tier lives

Following the organisation's T1/T2/T3 scheme:

- **T1 Restricted** — staff PIN hashes, employee records, and any customer identifier a subject
  request touches. PIN hashes live in `employees` and ride to the store on `/sync`; they are
  **stripped unconditionally** from both console config reads and from the diff of both publish
  previews (**S7**), because no console screen needs one. Employee records — the roster, one
  employee, and the assignment list, whose rows name the person — need `console.people.read`,
  which only Owner and Admin hold
  ([ADR-0158](adr/0158-the-till-enforces-each-persons-own-permissions.md)); for any other role the
  same two config reads and the two previews take each staff member's name and code out of the
  `permissions` node, and the audit trail returns an `employee` entry without the staff code it
  records, so Ops and Viewer see who may do what, and whose record changed, by id only. A preview
  is redacted after its diff is computed, so a PIN reset still reads as a change to publish.
  Subject-request tooling exists ([ADR-0076](adr/0076-subject-request-tooling.md)) and hands the
  payload to a person — it never fulfils a rights request autonomously.
- **T2 Confidential** — prices, the compiled menu, tax rates, vendor terms. `ReadRevenue` is carved
  out of `Read` for exactly this (**S5**), so Ops and Viewer see the menu structure and not what
  anything costs.
- **T3 Internal** — fleet liveness, task health, audit metadata, this document.

**Logs and metrics carry no personal data by construction.** The request-tracing layer records the
method, the URI **path** and the status — never the query string, which on this server can carry a
pairing code, and never a body; the metrics label alphabet forbids names, emails, phones and
identifiers, with a compile-time assertion that a *metrics label* can never hold a ULID.

Log **fields** are a separate surface and carry a separate rule: identifiers and counts, never the
person (`crates/pos-edge/src/telemetry.rs`). Where a store keeps a **durable** log — a Windows box,
which has no journald — that rule is enforced by the writer rather than by review
([ADR-0117](adr/0117-a-headless-store-keeps-a-log.md)): the file excludes the pairing announcement and
both employee-authentication targets, so neither a pairing code nor the per-employee
sign-in/wrong-PIN/lockout stream reaches disk, and it is pinned at `info` so raising `RUST_LOG` to
diagnose a problem cannot make a `debug` span durable. On every platform, a Linux
store with journald included, a sign-in line names the device and never the person, and
`crates/pos-edge/tests/kiosk/sign_in_log.rs` holds that. Together they are why no attendance-and-failed-auth
record accumulates outside `SubjectStore`, where ADR-0035's masking and ADR-0076's erasure could not
reach it.

## 6. Supply chain and the artefact trust chain

- **The store verifies before it installs.** An OTA artefact is minisign-verified against a key list
  compiled into the binary; an unsigned or wrongly-signed artefact is refused, self-test failure
  rolls back ([ADR-0047](adr/0047-minisign-verification.md), [ADR-0092](adr/0092-artifact-trust-chain.md)).
  This is the control that limits what a compromised cloud can do to a store: it can publish a plan,
  and the store will still refuse a binary it cannot verify.
- **The signing key never touches CI or the VPS** (gates **H1**–**H3**). `release.yml` fails before
  it builds if the public half is unset.
- **Dependencies**: `cargo deny check advisories` on every PR and nightly; `deny.toml` also fixes the
  licence and source allow-lists.
- **Secrets**: a `gitleaks` job on every PR, over full history, installed from a pinned checksum
  rather than a third-party action.
- **Actions**: every GitHub Action is pinned to a commit SHA, enforced by `xtask actions-pinned`.

## 7. Inbound untrusted data

- **Guest QR ordering** is the only path where an unauthenticated stranger reaches the system. The
  token is HMAC-SHA256, verified in constant time, and binds `store_id` + `table_id`, so it cannot be
  forged without the server secret nor replayed on another table. Abuse is bounded by guardrails — per-table
  rate limit, business-hours gate, online-only gate, staff confirmation on by default — because the
  token is a *printed* credential and cannot expire on its own. The endpoint is off unless a secret is
  configured.
- **Webhooks out** are HMAC-signed (`webhook/sign.rs`) and pass an **SSRF filter** (`webhook/ssrf.rs`)
  before dispatch, with a circuit breaker that disables a dead endpoint rather than hammering it.
- **Relayed orders and pulled config** fail closed at the edge: a malformed order is acked
  `invalid_argument` rather than dropped or panicked; a malformed config node leaves the running
  session unchanged rather than blanking a trading store's menu.
- **Every ULID field parse in the cloud goes through one helper** (177 sites), so a malformed id is a
  named `400`, never a panic and never a silent default.
- **A CSV export hands a spreadsheet no formula.** An item's name, a translation and a fee's code and
  name are free text that whoever may author or import them chose, and a spreadsheet runs a cell
  that starts with `=`, `+`, `-`, `@`, a tab or a carriage return. Each export writes such a cell with
  one leading `'` (`pos_cloud::export::escape_formula`), and the CSV import takes exactly that `'`
  back off, so a file exported and imported again is unchanged.

## 8. Open items

Ranked by what a real attacker would reach first. None is a live exposure today — **no production
tenant exists** — but each is a decision or a task before the first store trades.

| # | Item | Severity | Status |
| --- | --- | --- | --- |
| **S8** | The console config read returned the compiled `menu` node, so a Viewer could read prices (**T2**) through the config screen even after the placements route was closed | Medium — a role boundary that did not hold | **Closed** by the recommended answer: the priced nodes are redacted for a role without `ReadRevenue`, so Ops keeps the config screen and loses only the prices. Fixing it found a second priced node — `campaigns`, whose combo prices and discount amounts are the same class — and both are redacted |
| **P2** | On a headless Linux box the kernel keyring is not durable across a reboot. Answered by [ADR-0151](adr/0151-a-headless-linux-box-seals-its-secrets-with-systemd-creds.md): the edge seals its secrets under a vault key `systemd-creds` keeps (TPM2 when present, host key otherwise). Without a TPM2 a copied disk yields the credential; anyone running as `pos` or root on the live box can read it | Medium — availability, not disclosure; disclosure only from a copied disk of a box with no TPM2 | Built; hardware proof owed (gate P2) |
| **H12** | Publishing NATS `4222` makes the broker reachable wherever the store addresses are knowable. Restrict at the host firewall. Since [ADR-0310](adr/0310-the-event-bus-port-opens-only-when-the-deployer-opts-in.md) the port is published only where the deployer sets `NATS_PUBLIC=1` | Medium | Closed: the cell runs no message bus ([ADR-0363](adr/0363-events-reach-the-cloud-over-https-only-and-a-cell-runs-no-bus.md)) |
| **#312** | The JetStream caps are a fleet ceiling, not a per-store one, so one noisy store can consume the fleet's headroom | Low — availability | Closed: the cell runs no message bus ([ADR-0363](adr/0363-events-reach-the-cloud-over-https-only-and-a-cell-runs-no-bus.md)) |
| **#307** | A webhook delivery had no per-attempt id, so a receiver could not cheaply dedupe a retry | Low | **Closed** — deliveries carry `pos-delivery-id`, the page's identity, stable across every retry of that page |
| **#303** | The edge never learns its lease standing, so a superseded box still updates | Low | Flagged |
| **A4/#308** | The click-budget check cannot see an undeclared tap — it needs a browser e2e harness. Not a security control, but it is the reason no automated test drives a real browser today | Low | Flagged |

## 9. What the pentest (gate L5) should target

A generic web-app sweep will find little here and waste the engagement. The five places worth the
time, in order:

1. **The `/sync` store binding.** `require_store` is what stops one shop's key reading another's
   config, orders and staff PIN hashes. It was a real gap once (**S1**). Try every route under
   `/sync` with a key scoped to a different store, and with a store id that does not exist.
2. **Console RBAC.** 180 permission checks, hand-written per route. The interesting question is not
   whether they are present but whether any is the *wrong* one — the `ReadRevenue` carve-out (**S5**)
   and the PIN-hash leak (**S7**) were both exactly that. Enumerate `/admin` as a Viewer and as an Ops
   role and diff against what each should see.
3. **The pairing and activation exchanges.** Both are unauthenticated by necessity. Attack the
   budget (**S4**), the single-use property, and the five-minute TTL; try to pair a second device on
   one code, and to redeem a spent activation code.
4. **Guest QR.** Forge a token, replay one table's token on another, and try to walk the guardrails
   (rate limit, hours, online-only) rather than the signature.
5. **The `/internal` secret** ([ADR-0097](adr/0097-internal-route-authentication.md)) and the proxy denial in
   front of it: confirm the route is unreachable from outside *and* refuses a wrong secret from
   inside. Depth, not either alone.

Out of scope for the engagement, because it is a hardware property rather than a software one:
the TPM-sealed keyring (**P2**) and the physical custody of the signing key (**H1**–**H3**).

## 10. Regulatory posture

Not a legal opinion — the gates that need a person, restated so the pentest report can reference them:

- **Vietnam PDPD (Decree 13/2023)** — the lawful basis for processing must be confirmed and recorded
  before the first live store (**L1**); consent status, retention period and a DPIA are required for
  customer analytics (**L2**); a cross-border transfer needs a DTA or explicit consent (**L3**).
  `retention_days` is a value a person chooses, and the system enforces whatever it is told.
- **GDPR** — the tooling applies data minimisation and hands an EU-resident rights request to a named
  Data Protection contact (**L4**); it never fulfils one autonomously.
- **CCPA** — no flow to third-party ad tech or a data broker exists in this tree. If one is added, it
  may meet the "sale" definition and needs surfacing before it ships.
