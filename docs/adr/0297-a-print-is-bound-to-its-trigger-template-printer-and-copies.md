# ADR-0297 — A print is bound to its trigger, its template, its printer and its copies

**Status** Accepted 2026-12-24 (owner, in writing, option C) · **Owner** @maintainers-architecture · **Date** 2026-12-23 · Owner request of
2026-12-23 ("print templates bound to actions") · Extends
[ADR-0207](0207-a-receipt-is-a-structured-template-per-store-and-channel.md) · Relates to
[ADR-0100](0100-receipt-and-ticket-printing.md), [ADR-0112](0112-print-agents.md),
[ADR-0072](0072-floor-and-kitchen.md), [ADR-0160](0160-everything-a-store-runs-differently-is-published-configuration.md),
[ADR-0164](0164-a-receipt-is-reprinted-as-a-marked-copy-and-every-reprint-is-counted.md),
[ADR-0193](0193-conditions-and-reactions-are-written-in-cel.md),
[ADR-0246](0246-a-setting-has-one-source-and-publish-and-rollback-take-a-scope.md),
[ADR-0294](0294-one-role-catalogue-scoped-grants-and-a-denial-that-names-the-missing-permission.md)

It adds settings and enums to `pos-proto` and two console permissions, so a human reviewer approves
it before merge (AGENTS.md §6).

## Context

The owner asked to configure each printed document (kitchen ticket, order check, bill check, final
check) and to bind templates to the acts that print them. What is configurable today:

- **Templates:** the `receipt` node (ADR-0207) gives the receipt, its copy, the pre-bill and a record
  slip a base template and one per sales channel: header and footer keys, optional sections, custom
  fields. The legal body stays in code. Kitchen tickets are not templated.
- **Where:** the `devices` node puts a printer on a station or none (the receipt printer); a till's
  `TERMINAL` entry may name its own receipt printer (ADR-0160 decision 4). A ticket goes to its line's
  station, failing over once to the plan's backup.
- **When:** fixed in code at each act's commit: a settle prints the receipt
  (`printing.receipt_printed_on_settle`), a fire one ticket per line, `billing.check.print` a
  pre-bill, a void of a paid bill a slip, a shift close its report (`shift.close_report`), a
  delivery order its slip.
- **Reactions** (ADR-0193) run one catalogue act when a till trigger fires, so a till can already
  press `billing.check.print` for itself. They run on the till, not after an edge commit, so nothing
  edge-originated (a QR auto-fire, a delivery order) can trigger them.

Missing: copies, a second printer for the same document, an order check for the pass, a ticket
template, and more than one template per kind.

## Options considered

| Option | Pros | Cons |
|---|---|---|
| A. A field per need (`receipt_copies`, `ticket_copies`, `extra_printer_ids`…) | Smallest each time | One field per kind × need; no new document; still no binding |
| B. Print through reactions: a print act a package reaction runs | Reuses the console's designer and CEL | Runs on a till, so a print depends on a screen being open; two tills print twice; no edge-originated trigger; a legal receipt would hang on a package |
| C. **Named templates and bindings on the `receipt` node, evaluated by the edge after the commit** (chosen) | One mechanism for every document; offline; today's prints are the bindings' defaults | A new structured setting and an edge print plan to test |

## Decision

1. **Document kinds** (`PRINT_DOCUMENT_KIND_*`): `KITCHEN_TICKET` (one per line at a station, as
   today), `ORDER_CHECK` (new: every line of one fire on one slip, with its stations and notes, no
   prices, for the pass or a runner), `PRE_BILL` (the bill check), `RECEIPT` (the final check),
   `RECEIPT_COPY`, `VOID_SLIP`, `SHIFT_REPORT`, `DELIVERY_SLIP`, `RECORD_SLIP`.
2. **Named templates**, a new setting `receipt.document_templates`: at most 64, each with a stable
   `template_id`, a `document_kind`, and ADR-0207's shape (header and footer keys, sections, custom
   fields, person's copies), sections being those its kind offers. Authored in the console at tenant,
   brand, store-group or store scope, published and rolled back as any setting (ADR-0246), persisted
   by the edge. `receipt.templates` stays the channel-picked default for guest paper.
3. **Bindings**, a new setting `receipt.print_bindings`: at most 64 of
   `{binding_id, when, document_kind, template_id?, target, copies, channels?}`.
   - `when` is a published event type the edge commits where it prints today:
     `sales.order_line.fired`, `billing.check.printed`, `billing.bill.settled`, `billing.bill.voided`,
     `cash.shift.closed`, `sales.order.opened`, `sales.order.confirmed_by_staff`. An event rather
     than an act, because a QR auto-fire and a delivery order commit the same events with no
     person's act; the cloud refuses a pair (event, kind) outside a fixed table.
   - `target` is `PRINT_TARGET_TILL` (the till's receipt printer, today's guest-paper rule; the
     store's receipt printer when no till acted),
     `_LINE_STATION` (each line's station with its backup, today's ticket rule), `_STATION` with a
     `station_id` (with its backup), or `_PRINTER` with a `device_id` (no failover). It names a
     printer's role in the store, never a person's.
   - `copies` is 0 to 5. Copy 2 onward of a receipt prints marked COPY (ADR-0164), is not a reprint
     event, and prints no personal value.
4. **Defaults and migration.** The edge holds today's prints as implicit bindings, one per
   (event, kind). A configured binding replaces the implicit one for its pair; other pairs print as
   today. No setting set prints exactly as before. `copies: 0` turns a default off, except where a
   setting already decides it, which stays its one source: the receipt on settle
   (`printing.receipt_printed_on_settle`) and the shift report (`shift.close_report`).
5. **The legal body is never a template's.** No template removes or reorders it; the country's
   required sections (VN R14: the item rows' modifiers) are refused at write for every guest-paper
   kind; a binding cannot target a receipt at a station printer, which is the kitchen's.
6. **Permissions.** `receipt.document_templates` needs a new `console.print_templates.manage`;
   `receipt.print_bindings` a new `console.print_bindings.manage` (Owner, Admin; bindings also Ops).
   A write without it answers `PERMISSION_DENIED` naming it (ADR-0294 decision 4), and the console
   shows the editor read-only with "You need: <label>". At the store a bound print needs nothing
   beyond the act that committed its event; a reprint keeps `billing.receipt.reprint`.
7. **Offline.** Bindings and templates are configuration on disk; the edge renders every job and
   sends it direct or to its agent's queue (ADR-0112). Job ids derive from the trigger's event, the
   binding and the copy, so a retry prints once. A binding with a token this release does not know is
   skipped and its pair's default prints; a missing printer answers `NO_PRINTER`, as today.

## Consequences accepted

- Additive `pos-proto` types and two register entries; the settings and permissions snapshots grow;
  the act's response gains, additively, the outcome of each extra print.
- The print calls in the edge's routes become one print plan in `pos-edge-printing`, tested against
  golden documents with no configuration, which must not change.
- Whether a configured receipt copy needs anything more than the COPY mark is to confirm by legal.
- Not decided here: a CEL condition on a binding, a void ticket to the kitchen, a logo.
