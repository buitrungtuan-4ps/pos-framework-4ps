# Glossary

**Status** Accepted · **Owner** @maintainers-domain · **Last reviewed** 2026-09-06

| Term | Meaning |
|---|---|
| **Tenant → Brand → Store** | Three-level ownership tree. Configuration inherits downwards and may be overridden at each level |
| **Edge** | The `pos_edge` runtime and the machine it runs on. Not necessarily in the shop: see **Edge placement** |
| **Edge placement** | Where a store's edge runs — `IN_STORE`, `HOSTED_BY_OPERATOR` or `HOSTED_BY_PLATFORM` ([ADR-0110](adr/0110-edge-placement-is-a-deployment-axis.md)). It decides what a store can *promise*: [ADR-0001](adr/0001-offline-first-store-autonomy.md)'s offline guarantee belongs to `IN_STORE` alone. Always the two words or the field name `edge_placement`, never a bare "placement" — that word already names a menu item's position on a channel (`MenuPlacement`) and a store's OTA rollout group |
| **Cloud** | The control plane (`pos_cloud`) plus PostgreSQL, NATS and object storage |
| **Print agent** | The device that owns a printer's transport and writes the bytes the edge rendered ([ADR-0112](adr/0112-print-agents.md)). A printer plugged into a till is unreachable from a box that is not in the shop, so an approved device may name a `TERMINAL` whose agent opens the transport for it. The edge still renders every byte and still owns the queue; the agent claims a job under a lease and acknowledges it. Once its claim says it carries one, a job may be a kick, which opens the drawer wired to a USB printer it writes ([ADR-0167](adr/0167-a-till-has-its-own-cash-drawer.md)). `pos_print_agent` is the binary |
| **Cell** | One complete, independent cloud deployment, named by a cell id (`vn1`, `jp1`) rather than a country, and the home of the tenants the signed cell directory maps to it ([ADR-0179](adr/0179-cells-the-directory-and-the-front-door.md)). `cloud.toml`'s optional `[cell]` section names it; without one, the deployment is the one cell `default`. Given a signed directory file, a cell checks it, answers from it, and redirects a request for a tenant homed elsewhere there (`302` for a browser, `307` for an API, never `301`) |
| **Outbox** | Durable local queue of domain events awaiting upload, written in the same transaction as the state change |
| **Lease** | Cloud-issued token proving that a given machine is the single active server for a store; prevents split-brain and duplicate receipt numbers |
| **Ring** | A batch of stores in a staged rollout: canary → wider → fleet |
| **Port / Adapter** | A trait we own / an implementation that talks to one specific external system |
| **Contract test** | A shared test suite that every implementation of a port must pass |
| **86** | Marking an item unavailable, immediately on every device and delivery channel |
| **Course** | A group of items intended to reach the table together |
| **Fire** | Sending items to the kitchen. Inventory is consumed at fire time, not at payment |
| **Bump** | Marking a kitchen ticket complete on the KDS |
| **Expo** | The pass; a screen aggregating bumped items per table for runners |
| **Comp** | An item given free of charge — distinct from a discount (price reduction) and a void (never happened) |
| **BOM** | Bill of materials: the ingredient recipe of a menu item, including per-modifier deltas |
| **Available-to-make** | Sellable quantity of a dish derived from shared ingredient stock: `floor(min(stock[i] / recipe[i]))` |
| **Business date** | The trading day a transaction belongs to, using the store's cut-off (default 04:00) rather than the calendar date |
| **Blind close** | Cash count entered before the system reveals the expected amount |
| **Split item** | A single line divided between two variants, such as a half-and-half pizza, with a configurable pricing rule |
| **Capability flag** | A boolean in the configuration tree that switches a product behaviour on or off, for example `tables_enabled` |
| **Cursor feed** | Pull-based event delivery where the consumer keeps its own position. **Not offered**: there is no public `GET /v1/events`; an integrator receives events by webhook ([integrate with the API](guides/integrate-with-the-api.md), Part 3) |
| **Rollup** | Pre-aggregated table maintained on ingest so dashboards never scan raw events |
| **Fiscalization** | The port and country crates implementing legal invoicing obligations |
| **Subject id** | Reference from an event to a record in the separate personal-data store, so erasure never rewrites the event log |
