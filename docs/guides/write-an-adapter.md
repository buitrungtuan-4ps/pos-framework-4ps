# Write an adapter

**Status** Accepted · **Owner** @maintainers-architecture · **Last reviewed** 2026-10-20

An adapter connects one external system — a payment terminal, a courier, a marketplace, an ERP — to a
**port** the core already defines. You never touch `pos-core`; you implement a trait and prove it with
the port's shared contract suite. If the suite passes, the adapter is swappable-in.

## The shape (every adapter is the same three parts)

1. **A transport seam** — the one place that touches the device, the store or the socket, plus a TLS
   sender on the tree's stack for a network provider.
2. **A pure core** — build the request, map the provider's replies to the port's types and its HTTP
   status to a `PortError`. No I/O here, so it is fully unit-testable.
3. **A stub-driven contract test** — a fake transport that speaks the provider's wire, driving the
   port's shared suite from `pos-contract-tests` with no network.

## Start from a generator, or from the template

**A printer, storage, card terminal, e-invoice, courier, ERP or delivery adapter** starts from a generated sandbox
([ADR-0176](../adr/0176-the-adapter-and-country-standard.md)):

```bash
cargo xtask new adapter --kind printer   # or storage, card, fiscal, courier, erp, delivery
```

It writes `crates/adapters/<kind>-sandbox` and its `members` line. The crate is a pure core over a
transport seam, and its `tests/contract.rs` already passes the port's suite. Every kind
but printer and storage also carries its `<family>.sandbox` descriptor (`card.sandbox`,
`einvoice.sandbox`, `courier.sandbox`, `erp.sandbox`, `delivery.sandbox`), which the generator
registers nowhere; step 4 says where it would go. The command names no vendor: rename the crate and the descriptor's id
when you write a real vendor's adapter from it.
Then do steps 4 to 7 below; the command has done the first three. It prints the README lines to
paste, which `cargo xtask crates` also shows.

### Try it with the courier sandbox

Generate a courier, the kind with the most to show: a network transport, a `<family>.sandbox`
descriptor, and the `ShippingDispatch` contract suite. It names no vendor, no endpoint and no
credential.

<!-- guide:command -->
```bash
cargo xtask new adapter --kind courier
```

Its descriptor is the sandbox's, serving every country and asking for no settings. This is what the
generator writes, as its golden file holds it:

<!-- guide:excerpt xtask/tests/golden/new-adapter/courier/lib.rs.golden -->
```rust
pub static PROVIDER: ProviderDescriptor = ProviderDescriptor {
    provider_id: "courier.sandbox",
    family: Family::Courier,
    name_key: "provider.courier.sandbox",
    countries: &[],
    fields: &[],
    capabilities: &[],
    sandbox: true,
};
```

Then prove it, with the port's own contract suite:

<!-- guide:verify -->
```bash
cargo test -p courier-sandbox
```

`cargo xtask crates` then lists the README lines to paste into the crates it uses, `pos-ports` and
`pos-proto` among them, which an owner reviews. The example is not meant to be kept: remove it with
`rm -r crates/adapters/courier-sandbox` and `git checkout -- Cargo.toml Cargo.lock`. `just guides`
runs these steps in a scratch worktree ([How a guide stays true](README.md#how-a-guide-stays-true)).

### A port no generator covers yet

It starts from [`templates/adapter-template`](../../templates/adapter-template/README.md), which is
being retired now that every vendor-facing kind has a generator (ADR-0176 decision 6). Until it is
removed, do steps 1 to 7.

## Steps

1. **Copy the template.** It is a scaffold, not a crate — the files carry a `.tmpl` suffix so the build
   ignores them until you fill them in.
   ```bash
   cp -r templates/adapter-template crates/adapters/<your-adapter>
   cd crates/adapters/<your-adapter>
   for f in $(find . -name '*.tmpl'); do mv "$f" "${f%.tmpl}"; done
   ```
2. **Fill in the placeholders** (`{{...}}`): the crate name, the port you implement, the provider's
   wire. The template's own [`README`](../../templates/adapter-template/README.md) has the full
   checklist; the load-bearing part is mapping each provider status to the right `PortError` — that is
   what the port's contract turns on.
3. **Register the crate**: add `"crates/adapters/<your-adapter>"` to `members` in the root `Cargo.toml`.
4. **Make it a vendor the console can offer.** This takes one descriptor, one line and two
   translations ([ADR-0153](../adr/0153-a-vendor-is-a-provider-the-cloud-chooses.md)).
   - **The descriptor.** Fill in `PROVIDER` in `src/lib.rs`:
     - the id `<family>.<vendor>`, which is stored in every connection and never renamed;
     - the countries it serves;
     - the settings it reads, typed as text, URL, number, choice, flag or secret.

     Declare only what the adapter reads. A secret is sealed by the cloud on arrival and never
     returned.
   - **The line.** Add the crate to `crates/pos-cloud/Cargo.toml` and to `registry()` in
     `crates/pos-cloud/src/providers.rs`. That registry lists the cloud's providers. A card driver
     runs on the edge, which has no registry: the binary composes the one terminal it drives
     (`Edge::with_card_terminal`, [ADR-0230](../adr/0230-a-card-is-taken-through-the-terminal-port-and-an-unknown-result-parks-the-bill.md)
     decision 1), so a card sandbox is registered nowhere. An e-invoice adapter is registered in the cloud like any other: it
     lists `einvoice.sandbox` today ([ADR-0225](../adr/0225-a-vietnamese-store-issues-its-e-invoice-and-the-cloud-submits-it.md)).
   - **The words.** Add `provider.<family>.<vendor>`, and a label for any field that is not shared, to
     the console's `en` and `vi` catalogues.

   The console's **Integrations** screen then lists the vendor under its family and draws its form
   from the schema. A tenant connects it for every store, or for one, and the cloud checks the
   settings against the same schema. Nothing in `pos-core`, `pos-proto`, the edge or the console
   changes.
5. **Make the contract suite pass**:
   ```bash
   cargo test -p <your-adapter>
   ```
6. **Document it**: a `CHANGELOG.md` entry (required for any change under `crates/`); a new ADR only if
   the provider's wire is genuinely a new shape, otherwise a note under the existing one.
7. **For an order connector, refuse a replayed webhook.** An `OrderConnector` (a delivery vendor's
   own webhook into `POST /connectors/…`) checks the vendor's timestamp or nonce wherever the vendor
   sends one, under the signature, and refuses a webhook outside a stated window. `verify` is handed
   the cloud's clock for this. The sandbox `delivery.demo` shows the shape: `x-demo-timestamp` and a
   five-minute window ([ADR-0283](../adr/0283-the-guest-page-gets-its-own-host-a-kiosk-is-locked-to-its-address-and-vendor-webhooks-are-limited-after-the-signature.md)
   decision 4).
8. `just preflight`.

## Learn from three worked examples

They are the same pattern at three providers — read whichever is closest to yours:

- [`crates/adapters/shipping-ahamove`](../../crates/adapters/shipping-ahamove) — a courier
  (`ShippingDispatch`), REST, stateful stub. [ADR-0058](../adr/0058-shipping-adapters.md).
- [`crates/adapters/erp-sap`](../../crates/adapters/erp-sap) — an ERP (`ErpSink`), nightly batch
  posting. [ADR-0059](../adr/0059-erp-adapter.md).
- [`crates/adapters/cloud-sync-http`](../../crates/adapters/cloud-sync-http) — the edge→cloud channel,
  stateless request/response. [ADR-0054](../adr/0054-edge-cloud-http-client.md).

## What does *not* go in the adapter

The retry queue, error mailbox, circuit breaker, and latency chart wrap *any* implementation of the
port and live with the dispatch wiring — not inside your adapter. Keep the adapter to request-shaping
and status-mapping. The exact provider endpoint strings and auth are confirmed against the live API in
the gated integration lane, never guessed in the fast unit tests.
